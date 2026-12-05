"""The companion's read-only quest log."""

from functools import lru_cache

from gi.repository import Gdk, GLib, Gtk, Pango


QUALITY = ("#aaa59f", "#fff4dc", "#86e25e", "#81bbff", "#d096fa", "#ffb653", "#ead4aa", "#9fe1f1")
STYLE = b"""
.armada-quests {
    background: #100c08;
    color: #e8dcc0;
}
.armada-quests .quest-heading {
    background: linear-gradient(180deg, #322516, #181008);
    border-bottom: 1px solid #8c7040;
    padding: 5px 10px;
}
.armada-quests .quest-heading > label {
    color: #f3cf83;
    font-family: Georgia, serif;
    font-size: 20px;
    font-weight: bold;
}
.armada-quests .quest-pane {
    background: radial-gradient(ellipse at top, #21190f, #0c0906);
    border: 1px solid #785d37;
    border-radius: 4px;
}
.armada-quests list { background: transparent; }
.armada-quests .quest-zone {
    color: #d3b47d;
    background: #241911;
    padding: 4px 7px;
    margin-top: 3px;
    font-weight: bold;
}
.armada-quests row.quest-list-row {
    margin: 3px 0;
    border: 1px solid transparent;
    border-radius: 4px;
    background: rgba(26, 20, 14, 0.7);
    outline-offset: -2px;
}
.armada-quests row.quest-list-row:hover { background: #2a1e11; }
.armada-quests row.quest-list-row:selected {
    background: linear-gradient(180deg, #382718, #2a1c0e);
    border-color: #e8b955;
}
.armada-quests .quest-row-content {
    padding: 6px 8px;
    border-left: 3px solid transparent;
    border-radius: 3px;
}
.armada-quests .quest-focused .quest-row-content { border-left-color: #ffd100; }
.armada-quests .quest-mark { color: #ffd100; font-size: 22px; font-weight: bold; }
.armada-quests .quest-title, .armada-quests .quest-section { font-family: Georgia, serif; font-weight: bold; }
.armada-quests .quest-title { font-size: 17px; }
.armada-quests .quest-detail-title { font-size: 22px; }
.armada-quests .quest-section { color: #f3cf83; font-size: 17px; }
.armada-quests .quest-meta { color: #c6b79b; font-size: 12px; }
.armada-quests .quest-ready { color: #a7dc75; }
.armada-quests .quest-failed { color: #ff8273; }
.armada-quests .quest-open { color: #f3cf83; }
.armada-quests progressbar trough {
    min-height: 5px;
    background: #100b07;
    border: 1px solid #59411e;
}
.armada-quests progressbar progress {
    min-height: 5px;
    background: linear-gradient(180deg, #e8c255, #9d601e);
}
.armada-quests .quest-paper {
    color: #291a0e;
    background: linear-gradient(130deg, #f3d9a4, #dec08d 68%, #c8a171);
    box-shadow: inset 0 0 0 1px #eaca8c;
    border: 1px solid #9b7545;
    border-radius: 4px;
    padding: 9px 10px;
}
.armada-quests .quest-paper .quest-section { color: #3f2716; }
.armada-quests .quest-reward-heading { color: #513620; font-weight: bold; }
.armada-quests .quest-reward {
    background: linear-gradient(180deg, #39291e, #241a13);
    color: #f4e6c9;
    border: 1px solid #805f3b;
    border-radius: 3px;
    padding: 4px 7px;
}
.armada-quests .quest-reward-icon {
    color: #ead092;
    background: #17110d;
    border: 1px solid #85694c;
    border-radius: 3px;
    min-width: 28px;
    min-height: 28px;
}
"""


@lru_cache(maxsize=1)
def _install_style(display):
    provider = Gtk.CssProvider()
    provider.load_from_data(STYLE)
    Gtk.StyleContext.add_provider_for_display(display, provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION + 2)


def _label(value="", *classes, wrap=False):
    widget = Gtk.Label(label=value, xalign=0, wrap=wrap, wrap_mode=Pango.WrapMode.WORD_CHAR,
                       ellipsize=Pango.EllipsizeMode.NONE if wrap else Pango.EllipsizeMode.END)
    for css_class in classes:
        widget.add_css_class(css_class)
    return widget


def _colored_label(value, color, *classes, wrap=False):
    widget = _label("", *classes, wrap=wrap)
    widget.set_markup(f'<span foreground="{color}">{GLib.markup_escape_text(value)}</span>')
    return widget


def _difficulty(quest, log):
    if quest.trivial:
        return "#a5a29b"
    if not quest.level or not log.player_level:
        return "#f3cf83"
    diff = quest.level - log.player_level
    if diff >= 5:
        return "#ff6d62"
    if diff >= 3:
        return "#ff9859"
    if diff >= -2:
        return "#ffdc6a"
    return "#8bd278" if diff >= -log.trivial_range else "#a5a29b"


def _status(quest):
    return "Ready to turn in" if quest.status == "Complete" else quest.status


def _summary(quest):
    if status := _status(quest):
        return status, "quest-failed" if status == "Failed" else "quest-ready"
    pending = [obj.line or "Objective" for obj in quest.objectives if not obj.done]
    if not pending:
        return quest.waypoint, "quest-meta"
    return pending[0] + (f"  +{len(pending) - 1} more" if len(pending) > 1 else ""), "quest-meta"


def _coin_text(copper):
    gold, remainder = divmod(copper, 10000)
    silver, copper = divmod(remainder, 100)
    return " ".join(f"{amount}{unit}" for amount, unit in ((gold, "g"), (silver, "s"), (copper, "c")) if amount)


class QuestsView(Gtk.Box):
    def __init__(self, texture, on_back):
        super().__init__(orientation=Gtk.Orientation.VERTICAL, spacing=4, vexpand=True)
        _install_style(self.get_display())
        self.add_css_class("armada-quests")
        self._log = None
        self._rows = {}
        self._shown = None

        header = Gtk.Box(spacing=10)
        header.add_css_class("quest-heading")
        back = Gtk.Button(label="Back to Home", tooltip_text="Back to Home")
        back.add_css_class("home-rail")
        back.connect("clicked", lambda _: on_back())
        header.append(back)
        self._heading = _label("Quests")
        header.append(self._heading)
        self.append(header)

        panes = Gtk.Grid(column_homogeneous=True, column_spacing=2, vexpand=True)
        self._list = Gtk.ListBox(selection_mode=Gtk.SelectionMode.SINGLE, margin_start=6, margin_end=6,
                                 margin_top=5, margin_bottom=5)
        self._message = _label("Waiting for quests", "quest-meta", wrap=True)
        self._message.set_margin_top(12)
        self._message.set_margin_start(6)
        self._list.set_placeholder(self._message)
        self._list.set_header_func(self._zone_header)
        self._list.connect("row-selected", self._select)
        self._list.connect("row-activated", lambda box, row: box.select_row(row))
        left, left_scroll = self._pane(self._list, texture("ui/kit/pane_left.png"))
        self._list.set_adjustment(left_scroll.get_vadjustment())
        panes.attach(left, 0, 0, 4, 1)

        self._detail = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8, margin_start=12, margin_end=12,
                               margin_top=11, margin_bottom=11)
        self._right, right_scroll = self._pane(self._detail, texture("ui/kit/pane_right.png"))
        self._right_scroll = right_scroll.get_vadjustment()
        self._right.set_visible(False)
        panes.attach(self._right, 4, 0, 3, 1)
        self.append(panes)

    @staticmethod
    def _zone_header(row, previous):
        zone = row.quest_zone
        row.set_header(_label(zone, "quest-zone") if zone and (previous is None or previous.quest_zone != zone) else None)

    @staticmethod
    def _pane(child, pixbuf):
        pane = Gtk.Overlay(hexpand=True, vexpand=True, overflow=Gtk.Overflow.HIDDEN)
        pane.add_css_class("quest-pane")
        scroll = Gtk.ScrolledWindow(hscrollbar_policy=Gtk.PolicyType.NEVER)
        scroll.set_child(child)
        pane.set_child(scroll)
        if pixbuf is not None:
            art = Gtk.Picture.new_for_paintable(Gdk.Texture.new_for_pixbuf(pixbuf))
            art.set_content_fit(Gtk.ContentFit.FILL)
            art.set_can_target(False)
            # The scroller sits over the frame art and determines its size.
            pane.set_child(art)
            pane.add_overlay(scroll)
            pane.set_measure_overlay(scroll, True)
        return pane, scroll

    def update(self, frame):
        log = frame.quest_log
        previous = self._log
        if log == previous:
            return
        self._log = log
        entries = log.entries if log else ()
        self._heading.set_text(f"Quests  {len(entries)}/{log.capacity}" if log and log.capacity else "Quests")
        self._message.set_text("Your quest log is empty." if log else "Waiting for quests")
        self._right.set_visible(bool(entries))

        old_entries = {quest.key: quest for quest in previous.entries} if previous else {}
        row = self._list.get_selected_row()
        selected_key = row.quest_key if row else None
        structure = [(quest.key, quest.zone) for quest in entries]
        restore_focus = False
        if structure != [(quest.key, quest.zone) for quest in old_entries.values()]:
            root = self.get_root()
            focus = root.get_focus() if root else None
            restore_focus = focus is not None and focus.is_ancestor(self._list)
            self._list.handler_block_by_func(self._select)
            for row in self._rows.values():
                self._list.remove(row)
            self._rows.clear()
            for quest in entries:
                row = Gtk.ListBoxRow()
                row.quest_key = quest.key
                row.quest_zone = quest.zone
                row.add_css_class("quest-list-row")
                self._list.append(row)
                self._rows[quest.key] = row
            self._list.handler_unblock_by_func(self._select)

        for quest in entries:
            row = self._rows[quest.key]
            old = old_entries.get(quest.key)
            if row.get_child() is None or old != quest or _difficulty(old, previous) != _difficulty(quest, log):
                self._update_row(row, quest)

        if entries and selected_key not in self._rows:
            selected_key = next((quest.key for quest in entries if quest.focused), entries[0].key)
        row = self._rows.get(selected_key)
        self._list.select_row(row)
        if row and restore_focus:
            row.grab_focus()
        self._select(self._list, row)

    def _update_row(self, row, quest):
        (row.add_css_class if quest.focused else row.remove_css_class)("quest-focused")
        content = Gtk.Box(spacing=9)
        content.add_css_class("quest-row-content")
        mark = _label("?" if _status(quest) == "Ready to turn in" else "!", "quest-mark")
        mark.set_width_chars(1)
        content.append(mark)
        words = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=3, hexpand=True)
        words.append(_colored_label(quest.title, _difficulty(quest, self._log), "quest-title"))
        summary, css = _summary(quest)
        if summary:
            words.append(_label(summary, css))
        if (value := quest.progress) is not None:
            progress = Gtk.ProgressBar(fraction=value, tooltip_text=f"Objective progress {value:.0%}")
            progress.update_property([Gtk.AccessibleProperty.LABEL], ["Objective progress"])
            words.append(progress)
        content.append(words)
        if quest.focused or quest.tracked:
            tag = _label("Focused" if quest.focused else "Tracked", "quest-meta")
            content.append(tag)
        row.set_child(content)

    def _select(self, _box, row):
        quest = self._log.entries[row.get_index()] if row else None
        shown = (quest, _difficulty(quest, self._log)) if quest else None
        if shown == self._shown:
            return
        previous, self._shown = self._shown, shown
        while child := self._detail.get_first_child():
            self._detail.remove(child)
        if quest is None:
            return
        if previous is None or previous[0].key != quest.key:
            self._right_scroll.set_value(0)
        self._show_detail(*shown)

    def _show_detail(self, quest, color):
        self._detail.append(_colored_label(quest.title, color, "quest-title", "quest-detail-title", wrap=True))
        metadata = (f"Level {quest.level}" if quest.level else "", quest.zone,
                    "Tracked" if quest.tracked else "", "Focused" if quest.focused else "")
        if any(metadata):
            self._detail.append(_label(" · ".join(filter(None, metadata)), "quest-meta", wrap=True))
        if status := _status(quest):
            self._detail.append(_label(status, "quest-failed" if status == "Failed" else "quest-ready", wrap=True))
        if quest.waypoint:
            self._detail.append(_label(f"Next: {quest.waypoint}", wrap=True))
        if quest.objectives:
            self._detail.append(_label("Objectives", "quest-section"))
            for objective in quest.objectives:
                row = Gtk.Box(spacing=8)
                mark = _label("✓" if objective.done else "•", "quest-ready" if objective.done else "quest-open")
                mark.set_width_chars(2)
                mark.update_property([Gtk.AccessibleProperty.LABEL], ["Completed" if objective.done else "Incomplete"])
                row.append(mark)
                words = _label(objective.line or "Objective", wrap=True)
                if objective.done:
                    words.add_css_class("quest-meta")
                row.append(words)
                self._detail.append(row)
        if quest.rewards:
            self._detail.append(self._rewards(quest.rewards))
        if quest.description:
            paper = self._paper("Description")
            paper.append(_label(quest.description, wrap=True))
            self._detail.append(paper)

    @staticmethod
    def _paper(title):
        paper = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=5)
        paper.add_css_class("quest-paper")
        paper.append(_label(title, "quest-section"))
        return paper

    def _rewards(self, rewards):
        paper = self._paper("Rewards")
        for title, group in (("Choose one", rewards.choices),
                             ("You will also receive" if rewards.choices else "You will receive", rewards.items),
                             ("You will learn", rewards.spells)):
            if group:
                paper.append(_label(title, "quest-reward-heading", wrap=True))
                for reward in group:
                    paper.append(self._reward_row(reward))
        amounts = []
        if rewards.xp:
            amounts.append(f"Experience {rewards.xp:,}")
        if rewards.money:
            amounts.append(_coin_text(rewards.money))
        if rewards.honor:
            amounts.append(f"Honor {rewards.honor:,}")
        if amounts:
            paper.append(_label(" · ".join(amounts), "quest-reward-heading", wrap=True))
        return paper

    @staticmethod
    def _reward_row(reward):
        if __package__:
            from .companion_home import action_icon
        else:
            from companion_home import action_icon

        row = Gtk.Box(spacing=7)
        row.add_css_class("quest-reward")
        if reward.icon and (pixbuf := action_icon(reward.icon)) is not None:
            icon = Gtk.Image.new_from_paintable(Gdk.Texture.new_for_pixbuf(pixbuf))
            icon.set_pixel_size(28)
        else:
            icon = Gtk.Label(label="◇")
        icon.add_css_class("quest-reward-icon")
        row.append(icon)
        color = QUALITY[reward.quality] if reward.quality < len(QUALITY) else QUALITY[1]
        name = reward.name if reward.usable else f"{reward.name} · Unusable"
        title = _colored_label(name, color if reward.usable else "#ff8273", wrap=True)
        title.set_hexpand(True)
        row.append(title)
        if reward.quantity > 1:
            row.append(_label(f"×{reward.quantity}"))
        return row
