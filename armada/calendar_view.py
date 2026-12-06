"""Read-only GTK Calendar room."""

from dataclasses import dataclass
from datetime import date

import gi

gi.require_version("Gtk", "4.0")
gi.require_version("Gdk", "4.0")
from gi.repository import Gtk, Pango

if __package__:
    from .rooms import CalendarState
    from .room_style import framed_surface, install_room_style
else:
    from rooms import CalendarState
    from room_style import framed_surface, install_room_style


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


class CalendarView(Gtk.Box):
    """Host with CalendarView(texture, on_back) and update(RoomStore.snapshot())."""

    def __init__(self, texture, on_back):
        super().__init__(orientation=Gtk.Orientation.VERTICAL, vexpand=True,
                         css_classes=["room-view", "armada-calendar"])
        install_room_style(self.get_display())
        self.texture = texture
        self.state = CalendarState()
        self.selection = _Selection()
        self.cells = ()
        self.rendered_day = None

        header = Gtk.Box(spacing=8, css_classes=["room-header", "calendar-header"])
        title = _label("Calendar", "room-title")
        title.set_valign(Gtk.Align.CENTER)
        title.set_hexpand(True)
        header.append(title)
        if on_back is not None:
            back = _button("Back to Home", lambda _: on_back())
            back.add_css_class("room-back")
            back.set_valign(Gtk.Align.CENTER)
            header.append(back)
        self.append(header)

        self.status = _label("", "calendar-status", wrap=True)
        self.append(self.status)
        self.body = Gtk.Grid(column_homogeneous=True, vexpand=True)
        self.append(self.body)

        months = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, hexpand=True, vexpand=True)
        month_header = Gtk.Box(spacing=4, css_classes=["calendar-month-bar"])
        self.prev = _button("◀", lambda _: self._turn(-1), css="calendar-arrow", name="Previous month")
        self.next = _button("▶", lambda _: self._turn(1), css="calendar-arrow", name="Next month")
        self.month_name = Gtk.Label(hexpand=True, ellipsize=Pango.EllipsizeMode.END,
                                    css_classes=["room-title", "calendar-month-name"])
        for widget in (self.prev, self.month_name, self.next):
            month_header.append(widget)
        months.append(month_header)

        grid = Gtk.Grid(column_homogeneous=True, row_spacing=2, column_spacing=2, vexpand=True)
        self.weekdays = [Gtk.Label(ellipsize=Pango.EllipsizeMode.END, css_classes=["calendar-weekday"])
                         for _ in range(7)]
        for index, name in enumerate(self.weekdays):
            grid.attach(name, index, 0, 1, 1)
        self.days = []
        for i in range(42):
            control = _button("", lambda _, index=i: self._pick_cell(index), css="calendar-day")
            control.add_css_class("room-paper")
            control.set_vexpand(True)
            grid.attach(control, i % 7, i // 7 + 1, 1, 1)
            self.days.append(control)
        months.append(grid)
        self.body.attach(framed_surface(months, self._texture("pane_left"), "room-list-pane"), 0, 0, 8, 1)

        details = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12, hexpand=True, vexpand=True,
                          css_classes=["calendar-details"])
        choices = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=5)
        self.scheduled = Gtk.CheckButton(label="Scheduled events", active=True)
        self.ongoing = Gtk.CheckButton(label="Ongoing events", active=True)
        for choice in (self.scheduled, self.ongoing):
            choice.connect("toggled", lambda _: self._render())
            choices.append(choice)
        self.filters = Gtk.MenuButton(popover=Gtk.Popover(child=choices), always_show_arrow=True,
                                      tooltip_text="Filter events shown for the selected day",
                                      css_classes=["calendar-filter"])
        details.append(self.filters)
        self.scroll = Gtk.ScrolledWindow(vexpand=True, hscrollbar_policy=Gtk.PolicyType.NEVER)
        details.append(self.scroll)
        self.body.attach(framed_surface(details, self._texture("pane_right"), "room-detail-pane"), 8, 0, 5, 1)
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
            control, other = (self.prev, self.next) if step < 0 else (self.next, self.prev)
            had_focus = control.has_focus()
            self._select_month(months[index])
            if had_focus and not control.get_sensitive():
                other.grab_focus()

    def _pick_cell(self, index):
        day = self.cells[index]
        month = day.replace(day=1)
        move_focus = month != self.selection.month and self.days[index].has_focus()
        self._select_month(month, day)
        if move_focus:
            self.days[self.cells.index(day)].grab_focus()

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

    def _texture(self, name):
        return self.texture(f"ui/kit/{name}.png") if self.texture else None

    def _icon(self, icon, size):
        if icon and (texture := self._texture(f"fid_{icon}")) is not None:
            image = Gtk.Image.new_from_paintable(texture)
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
        face = Gtk.Overlay(overflow=Gtk.Overflow.HIDDEN)
        face.set_child(Gtk.Box())
        if current and info and info.banner and (art := self._texture(f"fid_{info.banner}")) is not None:
            face.add_overlay(Gtk.Picture(paintable=art, content_fit=Gtk.ContentFit.COVER, can_target=False))
        number = Gtk.Label(label=str(day.day), halign=Gtk.Align.START, valign=Gtk.Align.START,
                           css_classes=["calendar-day-number"])
        name = self.state.full_date(day)
        today = day == self.state.today
        selected = day == self.selection.day
        if today:
            name += " · Today"
        if selected:
            name += " · Selected"
        for css, active in (("calendar-today", today), ("calendar-selected", selected),
                            ("calendar-other", not current)):
            (control.add_css_class if active else control.remove_css_class)(css)
        face.add_overlay(number)
        marks = Gtk.Box(spacing=3, halign=Gtk.Align.END, valign=Gtk.Align.END, margin_end=4, margin_bottom=3)
        if info and current:
            for icon in info.marks:
                marks.append(self._icon(icon, 16) or _label("●", "calendar-marker"))
            if info.ongoing and not info.marks:
                marks.append(_label("●", "calendar-marker"))
            if count := len(info.entries) + len(info.ongoing):
                name += f" · {count} event" + ("s" if count != 1 else "")
            if info.invited:
                marks.append(_label("!", "calendar-marker"))
                name += " · Pending invitation"
        face.add_overlay(marks)
        control.set_child(face)
        control.set_sensitive(info is not None)
        control.set_tooltip_text(name)
        control.update_property([Gtk.AccessibleProperty.LABEL], [name])

    def _render_day(self, month, focus_key=None):
        day = self.selection.day
        info = month.days[day.day - 1] if day and day.day <= len(month.days) else None
        full_date = self.state.full_date(day) if info else ""
        ongoing_label = self.state.word("CALENDAR_TOOLTIP_ONGOING", "Ongoing")
        scheduled = info.entries if info and self.scheduled.get_active() else ()
        ongoing = info.ongoing if info and self.ongoing.get_active() else ()
        visible = self.selection, info, full_date, ongoing_label, scheduled, ongoing
        if visible == self.rendered_day:
            return
        self.rendered_day = visible
        content = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        self.scroll.set_child(content)
        self.scroll.get_vadjustment().set_value(0)
        if info is None:
            content.append(_label("Choose a day.", "calendar-muted"))
            return
        content.append(_label(full_date, "calendar-date", wrap=True))
        entries = scheduled + ongoing
        if self.selection.event is not None:
            key = self.selection.event
            open_event = next((entry.event for entry in entries if entry.event.key == key), None)
            if open_event:
                self._render_event(content, open_event, focus_key is not None)
                return
            self.selection = _Selection(month.start, day)
        if not entries:
            message = "No events match these filters." if info.entries or info.ongoing else "Nothing on this day."
            content.append(_label(message, "calendar-muted", wrap=True))
            return
        for entry in scheduled:
            self._append_entry(content, entry, focus_key)
        if ongoing:
            content.append(_label(ongoing_label, "calendar-date"))
            for entry in ongoing:
                self._append_entry(content, entry, focus_key)

    def _append_entry(self, content, entry, focus_key):
        control = _button("", lambda _: self._open_event(entry.event.key), css="calendar-event", name=entry.title)
        row = Gtk.Box(spacing=8)
        if image := self._icon(entry.icon, 36):
            row.append(image)
        text = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2, hexpand=True)
        text.append(_label(entry.title, "calendar-event-title", wrap=True))
        if entry.subtitle:
            text.append(_label(entry.subtitle, "calendar-muted", wrap=True))
        row.append(text)
        control.set_child(row)
        content.append(control)
        if entry.event.key == focus_key:
            control.grab_focus()

    def _render_event(self, content, event, focus_back):
        back = _button("Back to day", lambda _: self._open_event(None))
        back.add_css_class("room-back")
        content.append(back)
        header = Gtk.Box(spacing=6)
        if image := self._icon(event.icon, 36):
            header.append(image)
        header.append(_label(event.title, "calendar-event-title", wrap=True))
        content.append(header)
        for line in event.details:
            content.append(_label(line, wrap=True))
        if event.actions:
            content.append(_label("Respond to invitations in WoW.", "calendar-muted", wrap=True))
        if focus_back:
            back.grab_focus()
