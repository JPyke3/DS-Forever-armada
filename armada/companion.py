#!/usr/bin/env python3
"""Read-only DS Forever lower display for the Linux launcher."""

import argparse
from dataclasses import dataclass
import json
from math import isfinite
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
from time import monotonic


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


def _log_revision(info):
    return info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns


class LogTail:
    def __init__(self, path):
        self.path = path
        self.identity = None
        self.offset = 0
        self.anchor = b""
        self.eof_revision = None
        self.recheck_at = 0.

    def read(self):
        if self.eof_revision is not None and monotonic() < self.recheck_at:
            try:
                if _log_revision(os.stat(self.path)) == self.eof_revision:
                    return LogRead("")
            except OSError:
                pass
        self.eof_revision = None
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
            if self.offset == info.st_size:
                self.eof_revision = _log_revision(info)
                self.recheck_at = monotonic() + 2.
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


@dataclass(frozen=True)
class QuestObjective:
    title: str
    have: int | None
    need: int
    done: bool

    @property
    def line(self):
        progress = f"{self.have}/{self.need}" if self.have is not None and self.need else ""
        return join(self.title, progress if progress not in self.title else "")


@dataclass(frozen=True)
class QuestReward:
    name: str
    icon: int
    quantity: int
    quality: int
    usable: bool


@dataclass(frozen=True)
class QuestRewards:
    choices: tuple[QuestReward, ...]
    items: tuple[QuestReward, ...]
    spells: tuple[QuestReward, ...]
    money: int
    xp: int
    honor: int


@dataclass(frozen=True)
class Quest:
    key: int
    title: str
    zone: str
    level: int
    trivial: bool
    tracked: bool
    focused: bool
    status: str
    waypoint: str
    description: str
    objectives: tuple[QuestObjective, ...]
    rewards: QuestRewards | None

    @property
    def progress(self):
        if not self.objectives:
            return None
        have = sum(min(obj.have or 0, obj.need) if obj.need else obj.done for obj in self.objectives)
        need = sum(obj.need or 1 for obj in self.objectives)
        return have / need


@dataclass(frozen=True)
class QuestLog:
    entries: tuple[Quest, ...]
    capacity: int
    player_level: int
    trivial_range: int


def _quest_int(value, default=0):
    digits = count(value)
    return int(digits) if digits else default


def _quest_rewards(rewards):
    def group(key):
        result = []
        for reward in rows(rewards.get(key), 4 if key == "sp" else 10):
            name = text(reward.get("n"))
            if not name and (key == "sp" or not _quest_int(reward.get("id"))):
                continue
            result.append(QuestReward(name or "…", _quest_int(reward.get("ic")),
                                      max(1, _quest_int(reward.get("c"))), _quest_int(reward.get("q"), 1),
                                      reward.get("u") is not False))
        return tuple(result)

    groups = (group("ch"), group("it"), group("sp"))
    amounts = tuple(_quest_int(rewards.get(key)) for key in ("m", "xp", "hon"))
    return QuestRewards(*groups, *amounts) if any(groups) or any(amounts) else None


def _quest_log(document):
    entries = tuple(rows(document["list"], 100))
    focus_id = _quest_int(document.get("focus"))
    focus = next((i for i, q in enumerate(entries) if focus_id and _quest_int(q.get("id")) == focus_id), None)
    if focus is None:
        focus = next((i for i, q in enumerate(entries) if q.get("focus") is True), None)
    quests = []
    seen = set()
    for i, quest in enumerate(entries):
        quest_id = _quest_int(quest.get("id"))
        key = quest_id if quest_id and quest_id not in seen else -i - 1
        seen.add(quest_id)
        status = next((label for flag, label in (("failed", "Failed"), ("ready", "Ready to turn in"),
                                                ("done", "Complete")) if quest.get(flag) is True), "")
        objectives = tuple(QuestObjective(text(obj.get("t")), _quest_int(obj.get("have"), None),
                                          _quest_int(obj.get("need")), obj.get("f") is True)
                           for obj in rows(quest.get("obj"), 32))
        description = quest.get("desc")
        lines = description[:4000].splitlines() if isinstance(description, str) else ()
        quests.append(Quest(
            key=key,
            title=text(quest.get("title")) or "Untitled quest",
            zone=text(quest.get("zone")),
            level=_quest_int(quest.get("lv")),
            trivial=quest.get("trivial") is True,
            tracked=bool(count(quest.get("watch"))),
            focused=i == focus,
            status=status,
            waypoint=text(quest.get("wp")),
            description="\n".join(text(line, 4000) for line in lines),
            objectives=objectives,
            rewards=_quest_rewards(object_at(quest, "rw")),
        ))
    return QuestLog(tuple(quests), _quest_int(document.get("maxQ")), _quest_int(document.get("plv")),
                    _quest_int(document.get("trivRange"), 5))


def quest_rows(quests):
    result = []
    for quest in quests:
        tracked = "Focused" if quest.focused else "Tracked" if quest.tracked else ""
        details = [join(level(quest.level), quest.zone, tracked, quest.status)]
        details.extend(join(obj.line, "Done" if obj.done else "") for obj in quest.objectives[:8] if obj.line)
        result.append((quest.title, "\n".join(filter(None, details))))
    return tuple(result) or (("No quests in the quest log", ""),)


def location_row(place):
    x, y = place.get("x"), place.get("y")
    coordinates = ""
    if all(type(n) in (int, float) and 0 <= n <= 1 for n in (x, y)):
        coordinates = f"{x:.1%}, {y:.1%}"
    zone, subzone = text(place.get("zone")), text(place.get("subzone"))
    return join(zone, subzone if subzone != zone else "", coordinates)


WAITING = (("Waiting for game data", ""),)


def number(value):
    return value if type(value) in (int, float) and abs(value) < 10**16 and isfinite(value) else None


def ratio(value, maximum):
    value, maximum = number(value), number(maximum)
    if value is None or maximum is None or maximum <= 0:
        return None
    return max(0., min(1., value / maximum))


def point(obj):
    x, y = number(obj.get("x")), number(obj.get("y"))
    return (x, y) if x is not None and y is not None and 0 <= x <= 1 and 0 <= y <= 1 else None


@dataclass(frozen=True)
class MapState:
    zone: str = ""
    location: str = ""
    pvp: str = ""
    position: tuple[float, float] | None = None
    facing: float = 0.
    markers: tuple[tuple[str, float, float], ...] = ()
    world: tuple[int, float, float] | None = None
    rect: tuple[int, float, float, float, float] | None = None
    indoors: bool = False
    map_id: int | None = None


@dataclass(frozen=True)
class Action:
    slot: int
    kind: str
    name: str
    icon: int | None
    appearance: str
    selected: bool


@dataclass(frozen=True)
class Cast:
    name: str
    channel: bool
    duration: float
    ends_at: float


@dataclass(frozen=True)
class Track:
    kind: str
    fill: float
    rested: float = 0.


@dataclass(frozen=True)
class CastSlot:
    name: str
    icon: int | None
    count: int | None
    dimmed: bool


EMPTY_CAST_BELT = (None,) * 8


@dataclass(frozen=True)
class CastBelt:
    base: tuple[CastSlot | None, ...] | None = None
    combat: tuple[CastSlot | None, ...] | None = None
    party: tuple[CastSlot | None, ...] | None = None
    show_combat: bool = False
    show_party: bool = False

    @staticmethod
    def slots(entries):
        slots = list(EMPTY_CAST_BELT)
        for entry in rows(entries, 32):
            slot = entry.get("s")
            if type(slot) is not int or not 1 <= slot <= len(slots):
                continue
            kind = text(entry.get("k"), 16)
            name = text(entry.get("n"), 80)
            if kind == "command":
                key = text(entry.get("key"), 48)
                if not key:
                    continue
                name = name or key
            elif kind == "macro":
                if not name:
                    continue
            else:
                item_id = entry.get("id")
                if type(item_id) is not int or item_id <= 0:
                    continue
                name = name or ("Item" if kind == "item" else "Mount" if kind == "mount" else "Spell")
            fid = entry.get("i")
            icon = fid if type(fid) is int and 0 < fid < 2**32 else None
            quantity = entry.get("ct")
            item_count = quantity if kind == "item" and type(quantity) is int and quantity >= 0 else None
            dimmed = entry.get("q") == 1 or entry.get("miss") == 1 or item_count == 0
            if item_count == 1 and entry.get("cons") != 1:
                item_count = None
            slots[slot - 1] = CastSlot(name, icon, item_count, dimmed)
        return tuple(slots)

    def visible_slots(self, fight, party_mode):
        party_enabled = party_mode and self.show_party
        if fight and not (self.show_combat or party_enabled):
            return ()
        base = self.base or EMPTY_CAST_BELT
        combat = self.combat if fight and self.show_combat else None
        party = self.party if party_enabled else None
        return tuple(party_slot or combat_slot or base_slot
                     for party_slot, combat_slot, base_slot in zip(party or EMPTY_CAST_BELT,
                                                                  combat or EMPTY_CAST_BELT, base))


@dataclass(frozen=True)
class BagItem:
    id: int | None
    name: str
    icon: int | None
    count: int | None
    quality: int | None
    kind: str
    subtype: str
    item_level: int | None
    quest: bool


@dataclass(frozen=True)
class Bag:
    id: int
    name: str
    icon: int | None
    free: int | None
    slots: tuple[BagItem | None, ...]


MAX_BAG_SLOTS = 240


def bag_int(value, minimum, maximum):
    return value if type(value) is int and minimum <= value <= maximum else None


def decode_bags(document, entries):
    contents = {}
    loose = []
    for entry in entries:
        item = BagItem(
            id=bag_int(entry.get("id"), 1, 2**32 - 1),
            name=text(entry.get("name")) or "Unknown item",
            icon=bag_int(entry.get("icon"), 1, 2**32 - 1),
            count=bag_int(entry.get("count"), 0, 10**16 - 1),
            quality=bag_int(entry.get("quality"), 0, 8),
            kind=text(entry.get("itype")),
            subtype=text(entry.get("isub")),
            item_level=bag_int(entry.get("ilvl"), 1, 10000),
            quest=entry.get("cls") == 12 or entry.get("itype") == "Quest",
        )
        bag = bag_int(entry.get("bag"), 0, 5)
        slot = bag_int(entry.get("slot"), 1, MAX_BAG_SLOTS)
        if bag is not None and slot is not None:
            contents.setdefault(bag, {})[slot] = item
        elif "bag" not in entry and "slot" not in entry:
            loose.append(item)

    containers = {}
    for row in rows(document.get("bags"), MAX_BAG_SLOTS):
        bag = bag_int(row.get("bag"), 0, 5)
        size = bag_int(row.get("slots"), 1, MAX_BAG_SLOTS)
        if bag is not None and size is not None:
            containers[bag] = (row, size)

    if not containers:
        # Older logs can carry a flat item list and only the overall capacity.
        backpack = contents.setdefault(0, {})
        empty_slots = (slot for slot in range(1, MAX_BAG_SLOTS + 1) if slot not in backpack)
        backpack.update(zip(empty_slots, loose))
        total = bag_int(document.get("total"), 0, MAX_BAG_SLOTS) or 0
        used_by_other_bags = sum(max(slots) for bag, slots in contents.items() if bag)
        for bag, slots in contents.items():
            size = max(slots, default=0)
            if bag == 0:
                size = max(size, total - used_by_other_bags)
            if size:
                containers[bag] = ({"free": document.get("free")} if not used_by_other_bags else {}, size)

    inventory = []
    for bag, (row, size) in sorted(containers.items()):
        slots = contents.get(bag, {})
        inventory.append(Bag(
            id=bag,
            name=text(row.get("name")) or ("Backpack" if bag == 0 else f"Bag {bag}"),
            icon=bag_int(row.get("icon"), 1, 2**32 - 1),
            free=bag_int(row.get("free"), 0, size),
            slots=tuple(slots.get(slot) for slot in range(1, size + 1)),
        ))
    return tuple(inventory)


@dataclass(frozen=True)
class Assignment:
    name: str
    icon: int | None = None
    note: str = ""


@dataclass(frozen=True)
class ControllerSlot:
    position: int
    press: Assignment | None
    hold: Assignment | None = None


@dataclass(frozen=True)
class SpellRadial:
    number: int
    icon: int | None
    spells: tuple[Assignment, ...]


@dataclass(frozen=True)
class EquipmentSlot:
    position: int
    label: str
    item: str
    icon: int | None
    quality: int | None
    details: tuple[str, ...]


@dataclass(frozen=True)
class Equipment:
    slots: tuple[EquipmentSlot, ...]
    item_level: str
    ranged: bool
    relic: bool
    ammo: bool


@dataclass(frozen=True)
class CharacterRow:
    label: str
    value: str = ""
    detail: str = ""
    icon: int | None = None
    heading: bool = False
    depth: int = 0
    fill: float | None = None


def _file_id(value):
    return bag_int(value, 1, 2**32 - 1)


def _assignment(entry, fallback=""):
    name = text(entry.get("n")) or text(entry.get("key")) or fallback
    icon = _file_id(entry.get("i"))
    if not name and (item_id := count(entry.get("id"))):
        name = f"Game ID {item_id}"
    return Assignment(name or "Unknown assignment", icon,
                      "Not learned" if entry.get("k") is False else "") if name or icon else None


def _controller_sets(padmap, *, combat=False):
    result = {}
    for row in rows(padmap.get("sets"), 4):
        layer = bag_int(row.get("set"), 1, 4)
        if layer is None or not isinstance(row.get("slots"), list):
            continue
        slots = []
        for slot in rows(row["slots"], 8):
            position = bag_int(slot.get("pos"), 1, 8)
            if position is None:
                continue
            kind = slot.get("kind")
            if combat:
                shown = object_at(slot, "cf") if kind == "fixed" else object_at(slot, "c")
            else:
                shown = object_at(slot, "o") if kind == "combat" else slot
            press = None if kind == "none" else _assignment(shown)
            hold = _assignment(object_at(slot, "hc" if combat else "h"))
            slots.append(ControllerSlot(position, press, hold))
        result[("n", "lt", "rt", "lr")[layer - 1]] = tuple(slots)
    return tuple(result.items())


def _party_assignments(cfg):
    if not isinstance(cfg.get("slots"), (dict, list)):
        return ()
    slots = object_at(cfg, "slots")
    result = []
    for layer, prefix in (("n", ""), ("lt", "zl"), ("rt", "zr")):
        buttons = [(5, slots.get(prefix + "x")), (8, slots.get(prefix + "a"))]
        buttons.append((6, slots.get(prefix + "y") if prefix else cfg.get("yc")))
        result.append((layer, tuple(ControllerSlot(position, _assignment(entry or {}))
                                    for position, entry in buttons if entry is None or isinstance(entry, dict))))
    return tuple(result)


def _spell_radials(document):
    radials = []
    for row in rows(document, 12):
        radial = bag_int(row.get("u"), 1, 12)
        if radial is not None and isinstance(row.get("items"), list):
            spells = tuple(spell for item in rows(row["items"], 12) if (spell := _assignment(item)))
            radials.append(SpellRadial(radial, _file_id(row.get("ic")), spells))
    return tuple(radials)


def _equipment(document):
    def slot(entry, position):
        name = text(entry.get("item")) or ("Unknown item" if _file_id(entry.get("id")) else "")
        item_level = count(entry.get("ilvl"))
        durability = count(entry.get("dur"))
        quantity = count(entry.get("count"))
        detail = (f"Item level {item_level}" if item_level else "",
                  f"Durability {durability}%" if durability else "",
                  f"Quantity {quantity}" if quantity else "")
        tips = (join(text(row.get("t")), text(row.get("r"))) for row in rows(entry.get("tip"), 30))
        return EquipmentSlot(position, text(entry.get("name")), name, _file_id(entry.get("icon")),
                             bag_int(entry.get("quality"), 0, 8), tuple(filter(None, (*detail, *tips))))

    if not isinstance(document.get("slots"), list):
        return None
    slots = [slot(entry, position) for entry in rows(document["slots"], 19)
             if (position := bag_int(entry.get("slot"), 1, 19)) is not None]
    if document.get("ammoNeeded") is True:
        slots.append(slot(object_at(document, "ammo"), 0))
    item_level = number(document.get("ilvl"))
    return Equipment(tuple(slots), f"{item_level:g}" if item_level is not None else "",
                     document.get("rangedShown") is not False, document.get("relic") is True,
                     document.get("ammoNeeded") is True)


def _character_value(value):
    return text(value) or (str(value) if number(value) is not None else "")


def _stat_rows(document):
    for section in rows(document, 36):
        if heading := text(section.get("h")):
            yield CharacterRow(heading, heading=True)
        for stat in rows(section.get("r"), 120):
            label = text(stat.get("l")) or text(stat.get("k"))
            tips = stat.get("t")
            detail = "\n".join(filter(None, (text(tip, 1000) for tip in tips[:8]))) if isinstance(tips, list) else ""
            if label:
                yield CharacterRow(label, _character_value(stat.get("v")) or "?", detail)


def _character_entry(part, entry):
    label = text(entry.get("n"))
    if not label:
        return None
    value, fill = "", None
    details = [text(entry.get("desc"), 1000), text(entry.get("note"))]
    if part == "rep":
        bar = object_at(entry, "bar")
        value = join(text(bar.get("st")), text(bar.get("p")))
        fill = ratio(bar.get("cur"), bar.get("max"))
    elif part == "sk":
        value = text(entry.get("bt"))
        fill = ratio(entry.get("rank"), entry.get("max"))
    elif part == "cur":
        value = text(entry.get("qt")) or count(entry.get("q"))
    elif part == "sets":
        value = join("Equipped" if entry.get("eq") is True else "",
                     f"{entry['lost']} missing" if count(entry.get("lost")) and entry["lost"] else "")
    else:
        value = _character_value(entry.get("v"))
    details.extend(join(text(row.get("l")), _character_value(row.get("v")))
                   for row in rows(entry.get("w" if part == "sk" else "rows"), 25))
    if entry.get("fold") is True:
        details.append("Collapsed in WoW")
    return CharacterRow(label, value, "\n".join(filter(None, details)), _file_id(entry.get("icon")),
                        entry.get("h") is True and entry.get("hb") is not True,
                        bag_int(entry.get("d"), 0, 6) or int(entry.get("ch") is True), fill)


def _pvp_rows(document):
    rank, honor = object_at(document, "rank"), object_at(document, "honor")
    lines = object_at(rank, "lines")
    if rank.get("ok") is True:
        yield CharacterRow(text(lines.get("rank")) or text(rank.get("title")) or "Rank",
                           text(lines.get("progress")) or count(rank.get("level")),
                           "\n".join(filter(None, (text(lines.get(key)) for key in ("season", "seasonProgress", "desc")))),
                           fill=ratio(rank.get("earned"), rank.get("threshold")))
    elif unavailable := text(rank.get("unavailable")):
        yield CharacterRow(unavailable)
    currency = object_at(honor, "currency")
    if value := count(currency.get("have")) or count(honor.get("unitHonor")):
        yield CharacterRow(text(currency.get("name")) or "Honor", value, icon=_file_id(currency.get("icon")))
    for key, label in (("hkToday", "Honorable kills today"), ("hkLife", "Lifetime honorable kills")):
        if value := count(honor.get(key)):
            yield CharacterRow(label, value)


@dataclass(frozen=True)
class ControllerBand:
    fight: bool
    combat: bool
    live: bool
    actions: tuple[Action, ...]
    toolbar: tuple[str, ...]
    cast: Cast | None
    copper: int | None
    bag_space: tuple[int, int] | None


@dataclass(frozen=True)
class HomeFrame:
    in_world: bool = False
    character: tuple = WAITING
    party: tuple = WAITING
    quests: tuple = WAITING
    chat: tuple[tuple[str, str], ...] = ()
    place: MapState = MapState()
    focused_quest: tuple[str, str] | None = None
    quest_log: QuestLog | None = None
    party_visible: bool = False
    party_selection: int | None = None
    hud_live: bool = False
    fight: bool = False
    combat: bool = False
    layers: tuple[tuple[str, tuple[Action, ...]], ...] = ()
    toolbar: tuple[str, ...] = ()
    cast: Cast | None = None
    tracks: tuple[Track, ...] = ()
    copper: int | None = None
    bag_space: tuple[int, int] | None = None
    bags: tuple = WAITING
    rooms: tuple = ()
    bag_inventory: tuple[Bag, ...] | None = None
    active_layer: str = "n"
    cast_belt: CastBelt = CastBelt()
    party_mode: bool = False
    normal_assignments: tuple[tuple[str, tuple[ControllerSlot, ...]], ...] = ()
    combat_assignments: tuple[tuple[str, tuple[ControllerSlot, ...]], ...] = ()
    party_assignments: tuple[tuple[str, tuple[ControllerSlot, ...]], ...] = ()
    spell_radials: tuple[SpellRadial, ...] | None = None
    equipment: Equipment | None = None
    character_class: str = ""
    character_faction: str = ""
    character_icons: tuple[tuple[str, int], ...] = ()
    character_tabs: tuple[tuple[str, tuple[CharacterRow, ...] | None], ...] = ()

    @property
    def cast_slots(self):
        return self.cast_belt.visible_slots(self.fight, self.party_mode)

    def controller_band(self, now):
        actions = next((actions for layer, actions in self.layers if layer == self.active_layer), ())
        toolbar = self.toolbar if self.active_layer == "n" else ()
        cast = self.cast if self.cast and self.cast.ends_at > now else None
        return ControllerBand(self.fight and not self.party_mode, self.combat, self.hud_live, actions,
                              toolbar, cast, self.copper, self.bag_space)


class Companion:
    def __init__(self, path, observe=None):
        if __package__:
            from .rooms import RoomStore
        else:
            from rooms import RoomStore
        self.rooms = RoomStore()
        self.tail = LogTail(path)
        self.wcb = WcbAssembler()
        self.observe = observe
        self._clear()

    def _clear(self):
        self.rooms.clear()
        self.connected = False
        self.in_world = False
        self.logged_out = False
        self.party = self.quests = WAITING
        self.player = self.who = ("", "")
        self.experience = ""
        self.place = MapState()
        self.map_id = None
        self.chat = {}
        self.chat_session = None
        self.focused_quest = None
        self.quest_log = None
        self.party_visible = False
        self.party_mode = False
        self.party_selection = None
        self.hud = self.hud_state = {}
        self.active_layer = "n"
        self.toolbar = ()
        self.cast = None
        self.cast_belt = CastBelt()
        self.xp = self.watch = None
        self.copper = self.bag_space = None
        self.bags = WAITING
        self.bag_inventory = None
        self.equipment = None
        self.normal_assignments = self.combat_assignments = self.party_assignments = ()
        self.spell_radials = None
        self.character_class = self.character_faction = ""
        self.character_icons = ()
        self.character_tabs = {}

    def _map(self, place):
        if not place:
            return
        previous = self.place
        if place.get("ok") is False:
            self.map_id, self.place = None, MapState()
            return
        map_id = number(place.get("mapID"))
        if map_id is not None and map_id != self.map_id:
            previous = MapState()
            self.map_id = map_id
        markers = []
        if "pois" in place or "quests" in place:
            for key in ("pois", "quests"):
                for marker in rows(place.get(key), 120):
                    if xy := point(marker):
                        markers.append((key, *xy))
        else:
            markers = previous.markers
        facing = number(place.get("facing"))
        continent, north, west = (number(place.get(key)) for key in ("cont", "wx", "wy"))
        world = (continent, north, west) if type(continent) is int and north is not None and west is not None else None
        rect = object_at(place, "rect")
        c, top, bottom, left, right = (number(rect.get(key)) for key in ("c", "t", "b", "l", "r"))
        bounds = previous.rect
        if type(c) is int and None not in (top, bottom, left, right) and top > bottom and left > right:
            bounds = (c, top, bottom, left, right)
        indoors = place.get("indoors", previous.indoors) is True
        position = point(place) or previous.position
        if world is None and bounds and position:
            c, top, bottom, left, right = bounds
            world = (c, top - position[1] * (top - bottom), left - position[0] * (left - right))
        self.place = MapState(text(place.get("subzone")) or text(place.get("zone")) or previous.zone,
                              location_row(place) or previous.location,
                              text(place.get("pvp")) if "pvp" in place else previous.pvp,
                              position, previous.facing if facing is None else facing,
                              tuple(markers), world, bounds, indoors,
                              int(self.map_id) if self.map_id is not None else None)

    def _actionbar(self, actionbar):
        if hud := object_at(actionbar, "hud"):
            self.hud = hud
        layer = actionbar.get("activeLayer")
        if layer in ("n", "lt", "rt", "lr"):
            self.active_layer = layer
        if not (state := object_at(actionbar, "hudS")):
            return
        self.hud_state = state
        cs = object_at(state, "cs")
        start, end, now = (number(value) for value in (cs.get("s"), cs.get("e"), state.get("g")))
        self.cast = None
        if start is not None and end is not None and now is not None and start <= now < end:
            self.cast = Cast(text(cs.get("nm")) or "Casting", cs.get("k") == "h", end - start, monotonic() + end - now)

    def _actions(self):
        state = self.hud_state
        layouts = object_at(self.hud, "L")
        states = object_at(state, "L")
        looks = object_at(state, "F")
        result = []
        for key in ("n", "lt", "rt", "lr", "fr", "ho", "sc"):
            buttons = []
            by_slot = {row["p"]: row for row in rows(states.get(key), 8)
                       if type(row.get("p")) is int}
            for button in rows(layouts.get(key), 8):
                slot = button.get("p")
                if type(slot) is not int or not 1 <= slot <= 8:
                    continue
                fixed = text(button.get("fx"), 30)
                kind = text(button.get("k"), 30)
                st = by_slot.get(slot, {})
                look = object_at(looks, f"{key}{slot}")
                icon = look.get("i", button.get("i"))
                appearance = ("empty" if not kind or look.get("e") == 0 else "range" if st.get("r") == 0
                              else "power" if st.get("m") == 1 else "dim" if st.get("u") == 0 else "normal")
                buttons.append(Action(slot, fixed or kind, text(button.get("n"), 80),
                                      icon if type(icon) is int and 0 < icon < 2**32 else None,
                                      appearance, st.get("chk") == 1))
            if buttons:
                result.append((key, tuple(buttons)))
        return tuple(result)

    def _chat(self, chat):
        session = chat.get("s")
        if type(session) in (int, str) and session != self.chat_session:
            self.chat.clear()
            self.chat_session = session
        for line in rows(chat.get("lines"), 200):
            index, message = line.get("i"), text(line.get("text"), 800)
            if type(index) is int and message:
                self.chat[index] = (text(line.get("ch"), 24), message)
        self.chat = dict(sorted(self.chat.items())[-160:])

    def _bags(self, bag):
        if "equipped" in bag:
            self.equipment = _equipment(object_at(bag, "equipped"))
        if count(bag.get("money")):
            self.copper = bag["money"]
        free, total = count(bag.get("free")), count(bag.get("total"))
        if free and total and bag["free"] <= bag["total"]:
            self.bag_space = bag["total"] - bag["free"], bag["total"]
        if isinstance(bag.get("items"), list):
            entries = tuple(rows(bag["items"], MAX_BAG_SLOTS))
            self.bags = tuple((text(item.get("name")) or "Unknown item", count(item.get("count")))
                              for item in entries) or (("No bag items", ""),)
            self.bag_inventory = decode_bags(bag, entries)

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
                self.in_world |= bool(text(player.get("name")))
                self.player = (text(player.get("name")), join(level(player.get("level")), text(player.get("class"))))
            self._map(object_at(doc, "map") or player)
            self._actionbar(object_at(doc, "actionbar"))
            self._bags(object_at(doc, "bags"))
            self.in_world |= bool(self.place.zone) or self.hud.get("ok") is True
        elif kind == "castbar" and isinstance(doc.get("e"), list):
            self.cast_belt = CastBelt(
                CastBelt.slots(doc["e"]),
                CastBelt.slots(doc["f"]) if isinstance(doc.get("f"), list) else None,
                CastBelt.slots(doc["p"]) if isinstance(doc.get("p"), list) else None,
                show_combat=doc.get("show") == 1,
                show_party=doc.get("ps") == 1,
            )
        elif kind == "chat":
            self._chat(object_at(doc, "chat"))
        elif kind == "padmap":
            padmap = object_at(doc, "m")
            if isinstance(padmap.get("sets"), list):
                self.normal_assignments = _controller_sets(padmap)
                self.combat_assignments = _controller_sets(padmap, combat=True)
            dpad = object_at(padmap, "dpad")
            if dpad:
                directions = object_at(dpad, "d")
                self.toolbar = tuple(text(directions.get(str(i)), 24) for i in range(1, 5)) if dpad.get("on") is True else ()
        elif kind == "partycfg":
            self.party_assignments = _party_assignments(object_at(doc, "c"))
        elif kind == "sradial":
            radial = object_at(doc, "r")
            if isinstance(radial.get("list"), list):
                self.spell_radials = _spell_radials(radial["list"])
        elif kind == "pvp":
            if pvp := object_at(doc, "pvp"):
                self.character_tabs["pvp"] = tuple(_pvp_rows(pvp))
        elif kind == "party":
            party = object_at(doc, "p")
            if isinstance(party.get("m"), list):
                self.party = party_rows(party)
                self.party_mode = party.get("on") is True
                self.party_visible = self.party_mode or party.get("grp") is True
                selected = party.get("box")
                self.party_selection = selected if self.party_mode and type(selected) is int else None
        elif kind == "partybox":
            selected = doc.get("b")
            if self.party_mode and type(selected) is int:
                self.party_selection = selected
        elif kind == "quests":
            quest_log = object_at(doc, "q")
            if isinstance(quest_log.get("list"), list):
                self.quest_log = _quest_log(quest_log)
                self.quests = quest_rows(self.quest_log.entries)
                self.focused_quest = next((row for quest, row in zip(self.quest_log.entries, self.quests)
                                           if quest.focused), None)
        elif kind == "character":
            character = object_at(doc, "c")
            if "who" in character:
                who = object_at(character, "who")
                self.character_class = text(who.get("clsFile"), 24)
                self.character_faction = text(who.get("faction"), 24)
            if who := object_at(character, "who"):
                self.in_world |= bool(text(who.get("name")))
                detail = text(who.get("line")) or join(level(who.get("lvl")), text(who.get("race")), text(who.get("cls")))
                self.who = (text(who.get("name")), detail)
            if "tabs" in character:
                self.character_icons = tuple((key, icon) for key, value in object_at(character, "tabs").items()
                                             if (icon := _file_id(value)) is not None)
            for part in ("st", "pet", "sets", "rep", "sk", "cur", "sx"):
                if part not in character:
                    continue
                data = character[part]
                if not isinstance(data, list):
                    self.character_tabs[part] = None
                elif part in ("st", "pet"):
                    self.character_tabs[part] = tuple(_stat_rows(data))
                else:
                    self.character_tabs[part] = tuple(entry for row in rows(data, 1000)
                                                      if (entry := _character_entry(part, row)))
            if "petinfo" in character:
                pet = object_at(character, "petinfo")
                self.character_tabs["petinfo"] = (CharacterRow(
                    text(pet.get("name")) or "Pet", text(pet.get("line")),
                    "\n".join(filter(None, (text(pet.get(key)) for key in ("xpText", "happyText", "loyalty", "diet")))),
                    _file_id(pet.get("icon")),
                ),) if pet else None
            if xp := object_at(character, "xp"):
                cur, maximum = count(xp.get("cur")), count(xp.get("max"))
                if xp.get("show") is False:
                    self.experience = ""
                    self.xp = None
                elif xp.get("show") is True:
                    self.experience = text(xp.get("text")) or (f"{cur} / {maximum}" if cur and maximum else self.experience)
                    fill = ratio(xp.get("cur"), xp.get("max"))
                    if fill is not None:
                        reach = min(1., fill + (ratio(xp.get("rest"), xp.get("max")) or 0.))
                        self.xp = Track("xp", fill, reach)
            if "watch" in character:
                watch = object_at(character, "watch")
                bar = object_at(watch, "bar")
                fill = ratio(bar.get("cur"), bar.get("max"))
                shade = {1: "red", 2: "red", 3: "orange", 4: "yellow", 8: "blue"}.get(number(watch.get("r")), "green")
                self.watch = Track(shade, fill) if fill is not None and bar.get("p") is True else None

    def _character(self):
        name, description = (a or b for a, b in zip(self.who, self.player))
        result = [(name, description)] if name else []
        if self.experience:
            result.append(("Experience", self.experience))
        if self.place.location:
            result.append(("Location", self.place.location))
        return tuple(result) or WAITING

    def poll(self):
        read = self.tail.read()
        if self.observe:
            self.observe(read)
        if read.restarted:
            self.wcb = WcbAssembler(read.skip_line)
            self._clear()
        for doc in self.wcb.feed(read.data):
            self._accept(doc)
            self.rooms.accept(doc)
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
        state = self.hud_state
        combat = state.get("c") is True
        fight = combat and (state.get("aa") is True or state.get("ar") is True)
        return status, HomeFrame(
            in_world=self.in_world, character=self._character(), party=self.party, quests=self.quests, chat=tuple(self.chat.values()),
            place=self.place, focused_quest=self.focused_quest, quest_log=self.quest_log,
            party_visible=self.party_visible,
            party_selection=self.party_selection, hud_live=self.hud.get("ok") is True and state.get("bu") != 0,
            fight=fight, combat=combat, layers=self._actions(), toolbar=self.toolbar, cast=self.cast,
            tracks=tuple(track for track in (self.watch, self.xp) if track is not None),
            copper=self.copper, bag_space=self.bag_space, bags=self.bags,
            rooms=tuple(self.rooms.snapshot().items()),
            bag_inventory=self.bag_inventory,
            active_layer=self.active_layer,
            cast_belt=self.cast_belt, party_mode=self.party_mode,
            normal_assignments=self.normal_assignments, combat_assignments=self.combat_assignments,
            party_assignments=self.party_assignments,
            spell_radials=self.spell_radials, equipment=self.equipment, character_class=self.character_class,
            character_faction=self.character_faction, character_icons=self.character_icons,
            character_tabs=tuple(self.character_tabs.items()),
        )


def monitor_index(geometries, display):
    if len(geometries) < 2 or display == "windowed":
        return None
    key = lambda i: (geometries[i].y, geometries[i].x)
    choose = min if display == "upper" else max
    return choose(range(len(geometries)), key=key)


def load_layer_shell():
    from ctypes import CDLL, RTLD_GLOBAL
    import gi

    # Load before GTK so the layer-shell library can interpose libwayland-client.
    soname = "libgtk4-layer-shell.so.0"
    for library in (Path(__file__).with_name("layer-shell") / soname, soname):
        try:
            CDLL(library, mode=RTLD_GLOBAL)
            break
        except OSError:
            continue
    else:
        return None
    try:
        gi.require_version("Gtk4LayerShell", "1.0")
        from gi.repository import Gtk4LayerShell
    except (ImportError, ValueError):
        return None
    return Gtk4LayerShell


def create_application(path, display, enable_controls=False):
    import gi

    gaming_mode = display == "gaming-mode"
    layer_shell = load_layer_shell() if enable_controls and not gaming_mode else None
    gi.require_version("Gtk", "4.0")
    gi.require_version("Gdk", "4.0")
    from gi.repository import Gdk, Gio, GLib, Gtk
    if Gtk.check_version(4, 14, 0):
        raise RuntimeError("The companion needs GTK 4.14 or later.")
    if __package__:
        from .companion_home import HomeView, install_home_style
        from .ui import install_theme
        from .pad import watch as watch_pad
        from .terrain_view import TerrainView
        from .icon_view import IconView
        from .touch.controls import HUD_CLOSE_SECONDS
        from .touch.session import session_controls
    else:
        from companion_home import HomeView, install_home_style
        from ui import install_theme
        from pad import watch as watch_pad
        from terrain_view import TerrainView
        from icon_view import IconView
        from touch.controls import HUD_CLOSE_SECONDS
        from touch.session import session_controls

    if not Gtk.init_check() or Gdk.Display.get_default() is None:
        raise RuntimeError("GTK could not connect to a display")
    if layer_shell and not layer_shell.is_supported():
        layer_shell = None
    app = Gtk.Application(application_id="org.dsforever.Companion", flags=Gio.ApplicationFlags.NON_UNIQUE)
    window = None

    def activate(app):
        nonlocal window
        if window is not None:
            if not (layer_shell and layer_shell.is_layer_window(window)):
                window.present()
            return
        flavor = path.parent.parent
        controls = session_controls(flavor) if enable_controls else None
        companion = Companion(path, controls.observe if controls else None)
        gdk_display = Gdk.Display.get_default()
        install_theme(gdk_display)
        install_home_style(gdk_display)
        choices = ("upper", "lower", "windowed")
        selector = Gtk.DropDown.new_from_strings(["Upper display", "Lower display", "Windowed"])
        selector.set_selected(choices.index("lower" if gaming_mode else display))
        view = HomeView(HomeFrame(), selector, path, controls=controls)
        terrain = icons = None
        closing_at = None
        if (Path(__file__).with_name("harvest") / "dsf-casc-read").is_file():
            terrain = TerrainView(flavor.parent, lambda map_id, image: GLib.idle_add(view.set_terrain, map_id, image))
            icons = IconView(flavor.parent, lambda fid, rgba: GLib.idle_add(view.set_icon, fid, rgba))

        def refresh():
            status, frame = companion.poll()
            if closing_at is not None:
                if controls.sync_hud(False) or monotonic() >= closing_at:
                    window.destroy()
                    return GLib.SOURCE_REMOVE
                return GLib.SOURCE_CONTINUE
            view.refresh(status, frame)
            if controls:
                fullscreen = window.is_fullscreen() or (layer_shell is not None and layer_shell.is_layer_window(window))
                lower_visible = (selector.get_selected() == choices.index("lower") and (gaming_mode or monitors.get_n_items() > 1)
                                 and view.band.get_mapped() and fullscreen and not window.is_suspended())
                controls.sync_hud(bool(lower_visible and frame.in_world and frame.hud_live and frame.layers))
            if terrain and frame.in_world:
                canvas = view.map_view.canvas if view.active == "map" else view.radar
                if canvas.get_mapped():
                    terrain.request_frame(frame.place, canvas.get_width(), canvas.get_height())
            if icons and frame.in_world:
                icons.request(action.icon for _, layer in frame.layers for action in layer)
                icons.request(slot.icon for slot in frame.cast_slots if slot is not None)
                if view.active == "bags" and frame.bag_inventory:
                    icons.request(entry.icon for bag in frame.bag_inventory for entry in (bag, *bag.slots) if entry)
                elif view.active == "character":
                    icons.request(view.character_view.icon_ids())
                elif view.active == "controller":
                    icons.request(view.controller_view.icon_ids())
            return GLib.SOURCE_CONTINUE

        monitors = gdk_display.get_monitors()

        def place(*_args):
            nonlocal window
            if closing_at is not None:
                return
            available = [monitors.get_item(i) for i in range(monitors.get_n_items())]
            selector.set_visible(not gaming_mode and len(available) > 1)
            index = monitor_index([monitor.get_geometry() for monitor in available], choices[selector.get_selected()])
            use_layer = layer_shell is not None and index is not None
            replace = window is None or (layer_shell is not None and layer_shell.is_layer_window(window) != use_layer)
            if replace:
                previous = window
                window = Gtk.ApplicationWindow(application=app, title="DS Forever Companion",
                                               default_width=760, default_height=662)
                window.add_css_class("ds-screen")
                window.connect("close-request", close_request)
                if use_layer:
                    layer_shell.init_for_window(window)
                    layer_shell.set_layer(window, layer_shell.Layer.OVERLAY)
                    layer_shell.set_keyboard_mode(window, layer_shell.KeyboardMode.NONE)
                    layer_shell.set_exclusive_zone(window, -1)
                    for edge in (layer_shell.Edge.TOP, layer_shell.Edge.BOTTOM, layer_shell.Edge.LEFT, layer_shell.Edge.RIGHT):
                        layer_shell.set_anchor(window, edge, True)
                elif not gaming_mode:
                    watch_pad(window, view.pad_pressed)
                if previous is not None:
                    previous.set_child(None)
                    previous.destroy()
                window.set_child(view.root)
            if use_layer:
                layer_shell.set_monitor(window, available[index])
                window.set_visible(True)
            elif gaming_mode:
                window.fullscreen()
            elif index is None:
                window.unfullscreen()
            else:
                window.fullscreen_on_monitor(available[index])
            if replace and not use_layer:
                window.present()

        def close_request(window):
            nonlocal closing_at
            if not controls or controls.sync_hud(False):
                return False
            if closing_at is None:
                closing_at = monotonic() + HUD_CLOSE_SECONDS
                window.set_visible(False)
            return True

        selector.connect("notify::selected", place)
        change = monitors.connect("items-changed", place)
        timer = GLib.timeout_add(150, refresh)

        def cleanup(_app, removed):
            nonlocal window
            if removed == window:
                window = None
                GLib.source_remove(timer)
                view.close_keyboard()
                if terrain:
                    terrain.close()
                if icons:
                    icons.close()
                monitors.disconnect(change)
                app.disconnect(on_removed)

        on_removed = app.connect("window-removed", cleanup)
        place()
        refresh()

    app.connect("activate", activate)
    return app


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game_flavor", type=Path, metavar="GAME_FLAVOR", help="WoW flavor directory containing Logs/")
    parser.add_argument("--display", choices=("lower", "upper", "windowed", "gaming-mode"), default="lower",
                        help="screen on a multi-monitor setup (default: lower)")
    parser.add_argument("--game-controls", action="store_true", help="enable verified game window controls for a launcher-owned session")
    args = parser.parse_args(argv)
    path = args.game_flavor.expanduser() / "Logs" / "General.log"
    try:
        app = create_application(path, args.display, args.game_controls)
        if args.display == "gaming-mode":
            from gaming_mode import bottom_display, pause_bottom_shell
            socket = bottom_display(os.environ)
            if socket is None or os.environ.get("WAYLAND_DISPLAY") != str(socket):
                raise RuntimeError("The Gaming Mode companion needs Armada’s bottom display.")
            pause_bottom_shell()
    except (ImportError, OSError, ValueError, RuntimeError, subprocess.SubprocessError) as exc:
        print(f"DS Forever Companion could not start: {exc}", file=sys.stderr)
        return 1
    return app.run([sys.argv[0]])


if __name__ == "__main__":
    raise SystemExit(main())
