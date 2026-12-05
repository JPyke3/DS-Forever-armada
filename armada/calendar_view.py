"""Read-only GTK Calendar room."""

from dataclasses import dataclass
from datetime import date

import gi

gi.require_version("Gtk", "4.0")
gi.require_version("Gdk", "4.0")
from gi.repository import Gdk, Gtk, Pango

if __package__:
    from .rooms import CalendarState
else:
    from rooms import CalendarState


@dataclass(frozen=True)
class _Selection:
    month: date | None = None
    day: date | None = None
    event: tuple | None = None


def _label(text, css=None, *, wrap=False):
    widget = Gtk.Label(label=text, xalign=0, wrap=wrap, wrap_mode=Pango.WrapMode.WORD_CHAR)
    if css:
        widget.add_css_class(css)
    return widget


def _button(label, callback, *, css="home-rail", name=None):
    widget = Gtk.Button(label=label)
    widget.add_css_class(css)
    widget.connect("clicked", callback)
    if name:
        widget.set_tooltip_text(name)
        widget.update_property([Gtk.AccessibleProperty.LABEL], [name])
    return widget


def _game_action(label="", tooltip=None):
    widget = Gtk.Button(label=label, sensitive=False, opacity=.52, tooltip_text=tooltip)
    widget.add_css_class("home-rail")
    return widget


class CalendarView(Gtk.Box):
    """Host with CalendarView(texture, on_back) and update(RoomStore.snapshot())."""

    def __init__(self, texture, on_back):
        super().__init__(orientation=Gtk.Orientation.VERTICAL, spacing=4, vexpand=True)
        self.add_css_class("ds-panel")
        self.add_css_class("home-room")
        self.texture = texture
        self.state = CalendarState()
        self.selection = _Selection()
        self.cells = ()
        self.rendered_day = None

        header = Gtk.Box(spacing=8)
        title = _label("Calendar", "home-room-title")
        title.set_hexpand(True)
        header.append(title)
        if on_back is not None:
            back = _button("Back to Home", lambda _: on_back())
            back.set_valign(Gtk.Align.CENTER)
            header.append(back)
        self.append(header)

        self.status = _label("", "home-location", wrap=True)
        self.append(self.status)
        self.body = Gtk.Box(spacing=10, vexpand=True)
        self.append(self.body)

        months = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4, hexpand=True)
        month_header = Gtk.Box(spacing=4)
        self.prev = _button("‹", lambda _: self._turn(-1), name="Previous month")
        self.next = _button("›", lambda _: self._turn(1), name="Next month")
        self.month_name = Gtk.Label(hexpand=True, ellipsize=Pango.EllipsizeMode.END)
        self.month_name.add_css_class("ds-gold")
        for widget in (self.prev, self.month_name, self.next):
            month_header.append(widget)
        months.append(month_header)

        grid = Gtk.Grid(column_homogeneous=True, row_spacing=2, column_spacing=2)
        self.weekdays = [Gtk.Label(ellipsize=Pango.EllipsizeMode.END) for _ in range(7)]
        for index, name in enumerate(self.weekdays):
            grid.attach(name, index, 0, 1, 1)
        self.days = []
        for i in range(42):
            control = _button("", lambda _, index=i: self._pick_cell(index), css="home-calendar")
            grid.attach(control, i % 7, i // 7 + 1, 1, 1)
            self.days.append(control)
        months.append(grid)
        self.body.append(months)

        details = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4, hexpand=True)
        self.filters = _game_action(tooltip="Change Calendar filters in WoW")
        details.append(self.filters)
        self.scroll = Gtk.ScrolledWindow(vexpand=True, min_content_width=240,
                                         hscrollbar_policy=Gtk.PolicyType.NEVER)
        details.append(self.scroll)
        self.body.append(details)
        self._render()

    def update(self, rooms):
        state = rooms.get("calendar", CalendarState())
        if state == self.state:
            return
        self.state = state
        if not any(m.start == self.selection.month for m in state.months):
            self._select_month(state.home_month)
        else:
            self._render()

    def _select_month(self, month, day=None):
        today = self.state.today
        if day is None and today and today.replace(day=1) == month:
            day = today
        self.selection = _Selection(month, day)
        self._render()

    def _turn(self, step):
        months = tuple(m.start for m in self.state.months)
        index = months.index(self.selection.month) + step
        if 0 <= index < len(months):
            self._select_month(months[index])

    def _pick_cell(self, index):
        day = self.cells[index]
        self._select_month(day.replace(day=1), day)

    def dismiss_event(self):
        if self.selection.event is None:
            return False
        self._open_event(None)
        return True

    def _open_event(self, key):
        focus_key = key if key is not None else self.selection.event
        self.selection = _Selection(self.selection.month, self.selection.day, key)
        month = next(m for m in self.state.months if m.start == self.selection.month)
        self._render_day(month, focus_key)

    def _icon(self, icon, size):
        if icon and self.texture and (pixbuf := self.texture(f"ui/kit/fid_{icon}.png")) is not None:
            image = Gtk.Image.new_from_paintable(Gdk.Texture.new_for_pixbuf(pixbuf))
            image.set_pixel_size(size)
            return image
        return None

    def _render(self):
        state, selection = self.state, self.selection
        months = {m.start: m for m in state.months}
        month = months.get(selection.month)
        self.status.set_text(state.message)
        self.status.set_visible(bool(state.message))
        self.body.set_visible(month is not None)
        if month is None:
            self.cells = ()
            self.rendered_day = None
            self.scroll.set_child(None)
            return
        index = tuple(months).index(month.start)
        self.prev.set_sensitive(index > 0)
        self.next.set_sensitive(index < len(months) - 1)
        self.month_name.set_text(f"{state.month_name(month.start.month)} {month.start.year}")
        self.filters.set_label(state.word("CALENDAR_FILTERS", "Filters"))
        for i, label in enumerate(self.weekdays):
            name = state.weekday_name((state.first - 1 + i) % 7 + 1)
            label.set_text(name)
            label.set_tooltip_text(name)
        self.cells = month.grid(state.first)
        for control, day in zip(self.days, self.cells):
            target = months.get(day.replace(day=1))
            info = target.days[day.day - 1] if target and day.day <= len(target.days) else None
            self._render_cell(control, day, info, day.month == month.start.month)
        self._render_day(month)

    def _render_cell(self, control, day, info, current):
        face = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=1)
        number = Gtk.Label(label=str(day.day))
        name = self.state.full_date(day)
        if day == self.state.today:
            number.add_css_class("ds-gold")
            name += " · Today"
        if day == self.selection.day:
            face.add_css_class("home-picked")
            name += " · Selected"
        if not current:
            number.add_css_class("dim-label")
        face.append(number)
        marks = Gtk.Box(spacing=1, halign=Gtk.Align.CENTER)
        if info and current:
            if image := self._icon(info.banner, 13):
                marks.append(image)
            for icon in info.marks:
                marks.append(self._icon(icon, 10) or Gtk.Label(label="·"))
            if info.invited:
                marks.append(_label("!", "ds-gold"))
                name += " · Pending invitation"
        if marks.get_first_child() is None:
            marks.append(Gtk.Label(label=" "))
        face.append(marks)
        control.set_child(face)
        control.set_sensitive(info is not None)
        control.set_tooltip_text(name)
        control.update_property([Gtk.AccessibleProperty.LABEL], [name])

    def _render_day(self, month, focus_key=None):
        day = self.selection.day
        info = month.days[day.day - 1] if day and day.day <= len(month.days) else None
        full_date = self.state.full_date(day) if info else ""
        ongoing_label = self.state.word("CALENDAR_TOOLTIP_ONGOING", "Ongoing")
        visible = self.selection, info, full_date, ongoing_label
        if visible == self.rendered_day:
            return
        self.rendered_day = visible
        content = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=5)
        self.scroll.set_child(content)
        self.scroll.get_vadjustment().set_value(0)
        if info is None:
            content.append(_label("Choose a day.", "home-location"))
            return
        content.append(_label(full_date, "ds-gold", wrap=True))
        entries = info.entries + info.ongoing
        if self.selection.event is not None:
            key = self.selection.event
            open_event = next((entry.event for entry in entries if entry.event.key == key), None)
            if open_event:
                self._render_event(content, open_event, focus_key is not None)
                return
            self.selection = _Selection(month.start, day)
        if not entries:
            content.append(_label("Nothing on this day.", "home-location"))
            return
        for entry in info.entries:
            self._append_entry(content, entry, focus_key)
        if info.ongoing:
            content.append(_label(ongoing_label, "ds-gold"))
            for entry in info.ongoing:
                self._append_entry(content, entry, focus_key)

    def _append_entry(self, content, entry, focus_key):
        control = _button("", lambda _: self._open_event(entry.event.key), css="home-row", name=entry.title)
        row = Gtk.Box(spacing=5)
        if image := self._icon(entry.icon, 28):
            row.append(image)
        text = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2, hexpand=True)
        text.append(_label(entry.title, wrap=True))
        if entry.subtitle:
            text.append(_label(entry.subtitle, "home-location", wrap=True))
        row.append(text)
        control.set_child(row)
        content.append(control)
        if entry.event.key == focus_key:
            control.grab_focus()

    def _render_event(self, content, event, focus_back):
        back = _button("Back to day", lambda _: self._open_event(None))
        content.append(back)
        header = Gtk.Box(spacing=6)
        if image := self._icon(event.icon, 36):
            header.append(image)
        header.append(_label(event.title, "ds-gold", wrap=True))
        content.append(header)
        for line in event.details:
            content.append(_label(line, wrap=True))
        if event.actions:
            content.append(_label("Respond to invitations in WoW.", "home-location", wrap=True))
            actions = Gtk.FlowBox(column_spacing=4, row_spacing=4, selection_mode=Gtk.SelectionMode.NONE,
                                  homogeneous=True, max_children_per_line=3)
            for action in event.actions:
                actions.append(_game_action(action))
            content.append(actions)
        if focus_back:
            back.grab_focus()
