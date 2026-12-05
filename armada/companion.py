#!/usr/bin/env python3
"""Read-only WoW Companion dashboard for the Linux launcher."""

import argparse
from dataclasses import dataclass
import json
import os
from pathlib import Path
import re
import stat
import sys


READ_BYTES = 256 * 1024
BACKLOG_BYTES = 8 * 1024 * 1024
MAX_LINE_BYTES = 32 * 1024
MAX_DOCUMENT_BYTES = 2 * 1024 * 1024
MAX_PARTS = 4096
MAX_PENDING = 8
ANCHOR_BYTES = 64
MAGIC = b"WCB1|"
HEADER = re.compile(rb"([0-9]{1,10})\|([0-9]{1,4})/([0-9]{1,4})\|")


@dataclass
class Fragments:
    total: int
    parts: dict[int, bytes]
    size: int = 0


class WcbAssembler:
    def __init__(self, skip_line=False):
        self.carry = b""
        self.skip_line = skip_line
        self.pending: dict[int, Fragments] = {}
        self.last_seq = None
        self.gaps = 0

    def feed(self, chunk):
        pieces = chunk.replace(b"\x00", b"").split(b"\n")
        for i, piece in enumerate(pieces):
            complete = i < len(pieces) - 1
            if not self.skip_line and len(self.carry) + len(piece) <= MAX_LINE_BYTES:
                self.carry += piece
                if not complete:
                    break
                doc = self._line(self.carry)
                if doc is not None:
                    yield doc
            self.carry = b""
            self.skip_line = not complete

    def _line(self, raw):
        start = raw.find(MAGIC)
        if start == -1 or not (header := HEADER.match(raw, start + len(MAGIC))):
            return None
        seq, part, total = map(int, header.groups())
        key = seq - (part - 1)
        if seq > 2**31 - 1 or key < 0 or not 1 <= part <= total <= MAX_PARTS:
            return None
        if self.last_seq is not None and seq != self.last_seq + 1:
            self.gaps += 1
        self.last_seq = seq
        payload = raw[header.end():].rstrip(b"\r")
        if total > 1:
            group = self.pending.get(key)
            if group is None or group.total != total:
                self.pending.pop(key, None)
                if len(self.pending) == MAX_PENDING:
                    del self.pending[next(iter(self.pending))]
                self.pending[key] = group = Fragments(total, {})
            group.size += len(payload) - len(group.parts.get(part, b""))
            if group.size > MAX_DOCUMENT_BYTES:
                del self.pending[key]
                return None
            group.parts[part] = payload
            if len(group.parts) != total:
                return None
            del self.pending[key]
            payload = b"".join(group.parts[i] for i in range(1, total + 1))
        try:
            doc = json.loads(payload.decode("utf-8", errors="replace"))
        except (ValueError, RecursionError):
            return None
        if isinstance(doc, dict):
            if doc.get("type") == "hello":
                self.pending.clear()
            return doc
        return None


@dataclass(frozen=True)
class LogRead:
    status: str
    data: bytes = b""
    restarted: bool = False
    skip_line: bool = False


class LogTail:
    def __init__(self, path):
        self.path = path
        self.identity = None
        self.offset = 0
        self.anchor = b""

    def read(self):
        try:
            fd = os.open(self.path, os.O_RDONLY | os.O_NONBLOCK)
        except FileNotFoundError:
            restarted = self.identity is not None
            self.identity, self.offset, self.anchor = None, 0, b""
            return LogRead("Waiting for WoW to create General.log", restarted=restarted)
        except OSError as exc:
            return LogRead(f"Cannot open General.log: {exc.strerror}")
        try:
            info = os.fstat(fd)
            if not stat.S_ISREG(info.st_mode):
                return LogRead("General.log is not a regular file")
            identity = (info.st_dev, info.st_ino)
            # WoW can truncate and write past the old cursor between polls.
            restarted = (identity != self.identity or info.st_size < self.offset
                         or os.pread(fd, len(self.anchor), self.offset - len(self.anchor)) != self.anchor)
            offset = max(0, info.st_size - BACKLOG_BYTES) if restarted else self.offset
            skip_line = restarted and offset > 0 and os.pread(fd, 1, offset - 1) != b"\n"
            chunk = os.pread(fd, min(READ_BYTES, info.st_size - offset), offset)
            self.anchor = ((b"" if restarted else self.anchor) + chunk[-ANCHOR_BYTES:])[-ANCHOR_BYTES:]
            self.offset = offset + len(chunk)
            self.identity = identity
            return LogRead("", chunk, restarted, skip_line)
        except OSError as exc:
            return LogRead(f"Cannot read General.log: {exc.strerror}")
        finally:
            os.close(fd)


def object_at(obj, key):
    value = obj.get(key)
    return value if isinstance(value, dict) else {}


def text(value, limit=240):
    if not isinstance(value, str):
        return ""
    clean = "".join(c for c in value[:limit] if c >= " " and c != "\x7f").strip()
    return clean.encode("utf-8", errors="replace").decode("utf-8")


def count(value):
    return str(value) if type(value) is int and 0 <= value < 10**16 else ""


def level(value):
    number = count(value)
    return f"Level {number}" if number not in ("", "0") else ""


def join(*values):
    return " · ".join(filter(None, values))


def rows(value, limit):
    return (row for row in value[:limit] if isinstance(row, dict)) if isinstance(value, list) else ()


def party_rows(party):
    result = []
    members = tuple(rows(party.get("m"), 6))
    for member in members:
        unit = text(member.get("u"))
        if not unit:
            continue
        role = text(member.get("role"))
        status = ""
        if member.get("off") is True:
            status = "Offline"
        elif member.get("dead") is True:
            status = "Dead"
        elif member.get("rng") is False:
            status = "Out of range"
        title = text(member.get("n")) or "Unknown member"
        kind = {"player": "You", "pet": "Pet"}.get(unit, "")
        detail = join(kind, level(member.get("lv")), text(member.get("c")).title(),
                      role.title() if role != "NONE" else "", status)
        result.append((title, detail))
    pet = object_at(party, "pd")
    if pet and not any(member.get("u") == "pet" for member in members):
        result.append((text(pet.get("n")) or "Pet", "Pet away" if pet.get("k") == "call" else "Pet dead"))
    return tuple(result) or (("No party members", ""),)


def quest_rows(quests):
    result = []
    for quest in rows(quests, 100):
        title = text(quest.get("title")) or "Untitled quest"
        status = next((label for key, label in (("failed", "Failed"), ("ready", "Ready to turn in"),
                                                ("done", "Complete")) if quest.get(key) is True), "")
        tracked = "Focused" if quest.get("focus") is True else "Tracked" if count(quest.get("watch")) else ""
        details = [join(level(quest.get("lv")), text(quest.get("zone")), tracked, status)]
        for objective in rows(quest.get("obj"), 8):
            label = text(objective.get("t"))
            have, need = count(objective.get("have")), count(objective.get("need"))
            progress = f"{have}/{need}" if have and need not in ("", "0") else ""
            if label or progress:
                details.append(join(label, progress if progress not in label else "",
                                    "Done" if objective.get("f") is True else ""))
        result.append((title, "\n".join(filter(None, details))))
    return tuple(result) or (("No quests in the quest log", ""),)


def location_row(place):
    x, y = place.get("x"), place.get("y")
    coordinates = ""
    if all(type(n) in (int, float) and 0 <= n <= 1 for n in (x, y)):
        coordinates = f"{x:.1%}, {y:.1%}"
    zone, subzone = text(place.get("zone")), text(place.get("subzone"))
    return join(zone, subzone if subzone != zone else "", coordinates)


PAGES = ("Character", "Party", "Quests")
WAITING = (("Waiting for game data", ""),)


class Companion:
    def __init__(self, path):
        self.tail = LogTail(path)
        self.wcb = WcbAssembler()
        self._clear()

    def _clear(self):
        self.connected = False
        self.logged_out = False
        self.party = self.quests = WAITING
        self.player = self.who = ("", "")
        self.experience = self.location = ""

    def _accept(self, doc):
        kind = doc.get("type")
        if not isinstance(kind, str):
            return
        if kind in ("hello", "bye"):
            self._clear()
            self.logged_out = kind == "bye"
        if self.logged_out:
            return
        self.connected = True
        if kind in ("full", "pos"):
            player = object_at(doc, "player")
            if kind == "full" and player:
                self.player = (text(player.get("name")), join(level(player.get("level")), text(player.get("class"))))
            place = object_at(doc, "map") or player
            if place:
                self.location = location_row(place) or self.location
        elif kind == "party":
            party = object_at(doc, "p")
            if isinstance(party.get("m"), list):
                self.party = party_rows(party)
        elif kind == "quests":
            quests = object_at(doc, "q").get("list")
            if isinstance(quests, list):
                self.quests = quest_rows(quests)
        elif kind == "character":
            character = object_at(doc, "c")
            if who := object_at(character, "who"):
                detail = text(who.get("line")) or join(level(who.get("lvl")), text(who.get("race")), text(who.get("cls")))
                self.who = (text(who.get("name")), detail)
            if xp := object_at(character, "xp"):
                cur, maximum = count(xp.get("cur")), count(xp.get("max"))
                if xp.get("show") is False:
                    self.experience = ""
                elif xp.get("show") is True:
                    self.experience = text(xp.get("text")) or (f"{cur} / {maximum}" if cur and maximum else self.experience)

    def _character(self):
        name, description = (a or b for a, b in zip(self.who, self.player))
        result = [(name, description)] if name else []
        if self.experience:
            result.append(("Experience", self.experience))
        if self.location:
            result.append(("Location", self.location))
        return tuple(result) or WAITING

    def poll(self):
        read = self.tail.read()
        if read.restarted:
            self.wcb = WcbAssembler(read.skip_line)
            self._clear()
        for doc in self.wcb.feed(read.data):
            self._accept(doc)
        status = read.status
        if not status:
            if self.logged_out:
                status = "Logged out. Waiting for a character."
            elif self.connected:
                status = "Receiving WoW Companion data"
            else:
                status = "Waiting for WoW Companion add-ons. Enter the world in WoW."
            if self.wcb.gaps:
                status += f" · Sequence gaps: {self.wcb.gaps}"
        return status, (self._character(), self.party, self.quests)


def monitor_index(geometries, display):
    if len(geometries) < 2 or display == "windowed":
        return None
    key = lambda i: (geometries[i].y, geometries[i].x)
    choose = min if display == "upper" else max
    return choose(range(len(geometries)), key=key)


def create_application(path, display):
    import gi

    gi.require_version("Gtk", "4.0")
    from gi.repository import Gio, GLib, Gtk, Pango

    if not Gtk.init_check():
        raise RuntimeError("GTK could not connect to a display")
    app = Gtk.Application(application_id="org.dsforever.Companion", flags=Gio.ApplicationFlags.NON_UNIQUE)

    def activate(app):
        if window := app.get_active_window():
            window.present()
            return
        companion = Companion(path)
        window = Gtk.ApplicationWindow(application=app, title="DS Forever Companion", default_width=620, default_height=420)
        root = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10,
                       margin_top=12, margin_bottom=12, margin_start=14, margin_end=14)
        window.set_child(root)

        toolbar = Gtk.Box(spacing=8)
        title = Gtk.Label(label="DS Forever Companion", xalign=0, hexpand=True)
        title.add_css_class("title-3")
        toolbar.append(title)
        choices = ("upper", "lower", "windowed")
        selector = Gtk.DropDown.new_from_strings(["Upper display", "Lower display", "Windowed"])
        selector.set_selected(choices.index(display))
        toolbar.append(selector)
        close = Gtk.Button(label="Close")
        close.connect("clicked", lambda _button: window.close())
        toolbar.append(close)
        root.append(toolbar)

        stack = Gtk.Stack(vexpand=True)
        root.append(Gtk.StackSwitcher(stack=stack, halign=Gtk.Align.CENTER))
        root.append(stack)
        pages = []
        for name in PAGES:
            scroller = Gtk.ScrolledWindow(hscrollbar_policy=Gtk.PolicyType.NEVER)
            page = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12, margin_top=6, margin_end=10)
            scroller.set_child(page)
            stack.add_titled(scroller, name.lower(), name)
            pages.append(page)
        status = Gtk.Label(xalign=0, wrap=True, tooltip_text=str(path))
        status.add_css_class("dim-label")
        root.append(status)

        previous = [None] * len(pages)

        def refresh():
            message, panels = companion.poll()
            if status.get_text() != message:
                status.set_text(message)
            for i, (page, panel) in enumerate(zip(pages, panels)):
                if panel == previous[i]:
                    continue
                previous[i] = panel
                while child := page.get_first_child():
                    page.remove(child)
                for heading, detail in panel:
                    row = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
                    label = Gtk.Label(label=heading, xalign=0, wrap=True, wrap_mode=Pango.WrapMode.WORD_CHAR)
                    label.add_css_class("heading")
                    row.append(label)
                    if detail:
                        label = Gtk.Label(label=detail, xalign=0, wrap=True, wrap_mode=Pango.WrapMode.WORD_CHAR)
                        label.add_css_class("dim-label")
                        row.append(label)
                    page.append(row)
            return GLib.SOURCE_CONTINUE

        monitors = window.get_display().get_monitors()

        def place(*_args):
            available = [monitors.get_item(i) for i in range(monitors.get_n_items())]
            selector.set_visible(len(available) > 1)
            index = monitor_index([monitor.get_geometry() for monitor in available], choices[selector.get_selected()])
            if index is None:
                window.unfullscreen()
            else:
                window.fullscreen_on_monitor(available[index])

        selector.connect("notify::selected", place)
        change = monitors.connect("items-changed", place)
        timer = GLib.timeout_add(150, refresh)

        def cleanup(_app, removed):
            if removed == window:
                GLib.source_remove(timer)
                monitors.disconnect(change)
                app.disconnect(on_removed)

        on_removed = app.connect("window-removed", cleanup)
        refresh()
        place()
        window.present()

    app.connect("activate", activate)
    return app


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game_flavor", type=Path, metavar="GAME_FLAVOR", help="WoW flavor directory containing Logs/")
    parser.add_argument("--display", choices=("lower", "upper", "windowed"), default="lower",
                        help="screen on a multi-monitor setup (default: lower)")
    args = parser.parse_args(argv)
    path = args.game_flavor.expanduser() / "Logs" / "General.log"
    try:
        app = create_application(path, args.display)
    except (ImportError, ValueError, RuntimeError) as exc:
        print(f"DS Forever Companion could not start GTK4 with PyGObject: {exc}", file=sys.stderr)
        return 1
    return app.run([sys.argv[0]])


if __name__ == "__main__":
    raise SystemExit(main())
