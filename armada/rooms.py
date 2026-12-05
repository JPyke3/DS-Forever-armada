"""Read-only views of the room documents in WoW Companion's WCB1 stream."""

from calendar import monthrange
from dataclasses import dataclass, field, replace
from datetime import date, datetime, timedelta
import re
from types import MappingProxyType
from typing import Mapping


ROOM_KEYS = frozenset({"spellbook", "talents", "professions", "groupfinder", "social", "macros", "calendar"})


@dataclass(frozen=True)
class RoomRow:
    key: str
    title: str
    subtitle: str = ""
    detail: str = ""
    icon: int | None = None
    highlighted: bool = False


@dataclass(frozen=True)
class RoomSection:
    key: str
    title: str
    rows: tuple[RoomRow, ...] = ()
    message: str = ""


@dataclass(frozen=True)
class RoomState:
    sections: tuple[RoomSection, ...] = ()
    message: str = ""
    initial_section: str = ""


@dataclass(frozen=True)
class CalendarEvent:
    key: tuple
    title: str
    details: tuple[str, ...]
    icon: int | None
    actions: tuple[str, ...]


@dataclass(frozen=True)
class CalendarEntry:
    event: CalendarEvent
    title: str
    subtitle: str
    icon: int | None


@dataclass(frozen=True)
class CalendarDay:
    entries: tuple[CalendarEntry, ...] = ()
    ongoing: tuple[CalendarEntry, ...] = ()
    marks: tuple[int | None, ...] = ()
    banner: int | None = None
    invited: bool = False


@dataclass(frozen=True)
class CalendarMonth:
    start: date
    weekday: int
    days: tuple[CalendarDay, ...]

    def grid(self, first):
        lead = (self.weekday - first) % 7
        return tuple(self.start + timedelta(days=i - lead) for i in range(42))


@dataclass(frozen=True)
class CalendarState:
    months: tuple[CalendarMonth, ...] = ()
    today: date | None = None
    first: int = 1
    message: str = "Waiting for the calendar from WoW."
    words: Mapping[str, str] = field(default_factory=lambda: MappingProxyType({}))
    month_names: tuple[str, ...] = ()
    weekday_names: tuple[str, ...] = ()
    military: bool = False

    def word(self, key, fallback):
        return self.words.get(key) or fallback

    def format(self, key, fallback, *args):
        return _calendar_format(self.word(key, fallback), args) or _calendar_format(fallback, args)

    def month_name(self, month):
        return (self.month_names[month - 1] if self.month_names else "") or _CALENDAR_MONTHS[month - 1]

    def weekday_name(self, weekday):
        return (self.weekday_names[weekday - 1] if self.weekday_names else "") or _CALENDAR_WEEKDAYS[weekday - 1]

    def full_date(self, day):
        return self.format("FULLDATE", "%s, %s %d %d", self.weekday_name((day.weekday() + 1) % 7 + 1),
                           self.month_name(day.month), day.day, day.year)

    @property
    def home_month(self):
        if self.today is not None:
            current = self.today.replace(day=1)
            if any(m.start == current for m in self.months):
                return current
        return self.months[min(1, len(self.months) - 1)].start if self.months else None


_WAITING = RoomState(message="Waiting for this room's data from WoW.")
_CALENDAR_WAITING = CalendarState()
_MARKUP = re.compile(r"\|c[0-9a-fA-F]{8}|\|cn[A-Z0-9_]+:|\|r|\|[TA][^|]*\|[ta]|\|H[^|]*\|h([^|]*)\|h")


def _object(value):
    return value if isinstance(value, dict) else {}


def _list(value, limit):
    return value[:limit] if isinstance(value, list) else []


def _rows(value, limit):
    return (item for item in _list(value, limit) if isinstance(item, dict))


def _number(value, minimum=0, maximum=2**32 - 1):
    return value if type(value) is int and minimum <= value <= maximum else None


def _text(value, limit=256, *, code=False):
    if not isinstance(value, str):
        return ""
    value = value[:limit]
    if not code:
        value = _MARKUP.sub(lambda m: m[1] or "", value)
    value = "".join(c for c in value if c.isprintable() or c in "\n\t")
    value = value.encode("utf-8", errors="replace").decode("utf-8")
    return value if code else value.strip()


def _join(*values):
    return " · ".join(filter(None, values))


def _lines(*values):
    return "\n".join(filter(None, values))


def _stat(label, value):
    return f"{label} {value}" if (value := _number(value)) is not None else ""


def _fraction(value, maximum):
    a, b = _number(value), _number(maximum)
    return "" if a is None else str(a) if b is None else f"{a} / {b}"


def _spell_rows(items, book):
    for index, item in enumerate(_rows(items, 400)):
        kind = item.get("t")
        if (kind == 4 or (item.get("pas") is True and book.get("pas") is True)
                or (item.get("low") is True and book.get("ranks") is not True)):
            continue
        if not (name := _text(item.get("n"))):
            continue
        if kind == 2:
            required = _number(item.get("lvl"), 1)
            player = _number(book.get("lvl"), 1)
            if required is not None and (player is None or required > player):
                subtitle = f"Available at level {required}"
            else:
                subtitle = "See your trainer"
        else:
            subtitle = _join(_text(item.get("sub")), "Passive" if item.get("pas") is True else "",
                             "Pet command" if item.get("cmd") is True else "")
        needs = tuple(_text(_object(item.get(k)).get("t")) for k in ("rg", "tl"))
        yield RoomRow(str(index), name, subtitle, _lines(_text(item.get("d"), 1000), *needs),
                      _number(item.get("i"), 1))


def _spellbook(book):
    by_line = {}
    for item in _rows(book.get("items"), 400):
        if (index := _number(item.get("ln"), 1)) is not None:
            by_line.setdefault(index, []).append(item)
    tabs = []
    seen = set()
    for line in _rows(book.get("lines"), 25):
        index = _number(line.get("k"), 1)
        if index is None or index in seen or line.get("hide") is True:
            continue
        seen.add(index)
        tab_items = sorted(by_line.get(index, ()), key=lambda item: bool(_text(item.get("pf"))))
        tabs.append(RoomSection(f"line:{index}", _text(line.get("n")) or f"Skill line {index}",
                                tuple(_spell_rows(tab_items, book)), "No spells on this tab."))
    pet = _object(book.get("pet"))
    if pet.get("book") is True and _list(pet.get("items"), 40):
        tabs.append(RoomSection("pet", _text(pet.get("n")) or "Pet",
                                tuple(_spell_rows(_list(pet.get("items"), 40), book)), "No visible pet spells."))
    message = "WoW sent a shortened spellbook." if book.get("cut") is True else ""
    return RoomState(tuple(tabs), message or ("No spellbook tabs were reported." if not tabs else ""))


def _talents(tree):
    if tree.get("use") is False:
        unlock = _number(tree.get("unlock"), 1)
        return RoomState(message=_text(tree.get("lockw")) or
                         (f"Talents unlock at level {unlock}." if unlock else "Talents are locked."))
    schools = [RoomSection(f"school:{index}", _text(school.get("n")) or f"School {index}")
               for index, school in enumerate(_list(tree.get("groups"), 8), 1) if isinstance(school, dict)]
    names = {section.key for section in schools}
    grouped = {}
    states = {"full": "Max rank", "part": "Partially ranked", "open": "Available", "locked": "Locked", "grey": "Unavailable"}
    for node in _rows(tree.get("nodes"), 512):
        if not (node_id := _number(node.get("id"), 1)):
            continue
        school = f"school:{_number(node.get('g'), 1, 8)}"
        school = school if school in names else "other"
        rank = _fraction(node.get("rk"), node.get("max"))
        pending = _text(node.get("pend"))
        subtitle = _join(f"Rank {rank}" if rank else "", states.get(_text(node.get("st")), ""),
                         {"+": "Staged addition", "-": "Staged removal"}.get(pending, ""))
        row = RoomRow(str(node_id), _text(node.get("n")) or f"Talent {node_id}", subtitle,
                      icon=_number(node.get("i"), 1))
        r, c = _number(node.get("r")), _number(node.get("c"))
        grouped.setdefault(school, []).append(((r if r is not None else 99, c if c is not None else 99), row))
    if "other" in grouped:
        schools.append(RoomSection("other", "Other talents"))
    sections = tuple(replace(s, rows=tuple(row for _, row in sorted(grouped.get(s.key, ()), key=lambda entry: entry[0])),
                             message="No talents in this school.") for s in schools)
    pool = _object(tree.get("pool"))
    message = _join(_stat("Unspent points:", pool.get("have")), _stat("Spent:", pool.get("spent")),
                    "Staged changes" if tree.get("staged") is True else "")
    return RoomState(sections, message or ("No talent tree was reported." if not sections else ""))


def _talent_detail(doc):
    detail = _object(doc.get("sel"))
    if detail.get("none") is True:
        return None
    if not (node := _number(detail.get("id"), 1)):
        return None
    requirements = []
    for field, word, prefix in (("req", "t", ""), ("from", "n", "Prerequisite: ")):
        for entry in _rows(detail.get(field), 32):
            if name := _text(entry.get(word)):
                requirements.append(prefix + name + (" (met)" if entry.get("met") is True else " (unmet)"))
    next_rank = _text(detail.get("dn"), 1000)
    return str(node), _number(doc.get("sch"), 1, 8), _lines(_text(detail.get("d"), 1000),
                                                             f"Next rank: {next_rank}" if next_rank else "", *requirements)


def _skill(item):
    rank = _fraction(item.get("rank"), item.get("max"))
    mod = _number(item.get("mod"), -2**31, 2**31 - 1)
    return _join(f"Skill {rank}" if rank else "", f"{mod:+d} modifier" if mod else "")


@dataclass(frozen=True)
class _ProfessionOverview:
    owner: str
    active: int | None
    foreign: bool
    selected: str
    name: str
    section: RoomSection


@dataclass(frozen=True)
class _RecipeBook:
    owner: str
    profession: int
    foreign: bool
    section: RoomSection


def _profession_overview(doc):
    rows = []
    active = _number(doc.get("open"), 1)
    for item in _rows(doc.get("list"), 7):
        if not (key := _number(item.get("id"), 1)):
            continue
        buttons = []
        for button in _rows(item.get("btn"), 2):
            if name := _text(button.get("n")):
                tracking = _number(button.get("trk"), 0, 1)
                buttons.append(name if tracking is None else f"{name} ({'on' if tracking else 'off'})")
        rows.append(RoomRow(str(key), _text(item.get("name")) or f"Profession {key}", _skill(item),
                            _lines(*buttons), _number(item.get("icon"), 1), key == active))
    selected = _number(doc.get("sel"), 1)
    return _ProfessionOverview(_text(doc.get("who")), active, doc.get("foreign") is True,
                               str(selected) if selected is not None else "", _text(doc.get("openName")),
                               RoomSection("overview", "Overview", tuple(rows), "No professions were reported."))


def _recipe_book(doc):
    key = _number(doc.get("id"), 1)
    if key is None or not isinstance(doc.get("r"), list):
        return None
    categories = {cid: _text(category.get("name")) for category in _rows(doc.get("cats"), 512)
                  if (cid := _number(category.get("id"), 1)) is not None}
    result = []
    for recipe in _rows(doc["r"], 2000):
        if not (recipe_id := _number(recipe.get("id"), 1)):
            continue
        output = _object(recipe.get("out"))
        reagents = []
        for entry in _rows(recipe.get("reag"), 32):
            item, currency = _number(entry.get("item"), 1), _number(entry.get("cur"), 1)
            name = _text(entry.get("name")) or (f"Item {item}" if item else f"Currency {currency}" if currency else "")
            if name:
                need = _number(entry.get("need"))
                reagents.append(f"{need} × {name}" if need is not None else name)
        tip = tuple(_join(_text(t.get("t")), _text(t.get("r"))) for t in _rows(recipe.get("tip"), 16))
        requirements = tuple(f"Requires: {name}" for r in _rows(recipe.get("req"), 32)
                             if r.get("met") is not True and (name := _text(r.get("name"))))
        subtitle = _join(categories.get(_number(recipe.get("cat"), 1), ""), _stat("Craftable:", recipe.get("n")),
                         "Tracked" if recipe.get("track") is True else "")
        detail = _lines(_text(recipe.get("desc"), 1000), _stat("Cooldown, seconds:", recipe.get("cd")),
                        _text(recipe.get("why")), *tip, *requirements,
                        "Reagents: " + ", ".join(reagents) if reagents else "")
        result.append(RoomRow(str(recipe_id), _text(recipe.get("name")) or f"Recipe {recipe_id}", subtitle,
                              detail, _number(recipe.get("icon"), 1) or _number(output.get("icon"), 1)))
    title = _text(doc.get("name")) or "Recipes"
    note = _join(_skill(doc), "Foreign recipe book" if doc.get("foreign") is True else "")
    return _RecipeBook(_text(doc.get("who")), key, doc.get("foreign") is True,
                       RoomSection("recipes", title, tuple(result), note))


def _activity_ids(value):
    return tuple(n for item in _list(value, 80) if (n := _number(item, 1)) is not None)


@dataclass(frozen=True)
class _Catalogue:
    categories: tuple[RoomRow, ...]
    activities: Mapping[int, str]


def _catalogue(doc):
    categories = []
    names = {}
    for cat in _rows(doc.get("cats"), 64):
        if not (key := _number(cat.get("id"), 1)):
            continue
        activities = []
        for activity in _rows(cat.get("acts"), 512):
            aid = _number(activity.get("id"), 1)
            if aid is not None:
                name = _text(activity.get("n")) or _text(activity.get("full")) or f"Activity {aid}"
                names[aid] = name
                activities.append(_join(name, "Saved" if activity.get("sv") is True else ""))
        categories.append(RoomRow(str(key), _text(cat.get("n")) or f"Category {key}", detail=_lines(*activities)))
    return _Catalogue(tuple(categories), MappingProxyType(names))


def _member_bits(item):
    role = {"TANK": "Tank", "HEALER": "Healer", "DAMAGER": "Damage"}.get(_text(item.get("role")), "")
    return _join(_stat("Level", item.get("lvl")), _text(item.get("cn")) or _text(item.get("cls")).title(), role)


def _people(items, limit):
    for index, person in enumerate(_rows(items, limit)):
        tag, name = _text(person.get("tag")), _text(person.get("n"))
        if not (tag or name):
            continue
        status = ("Offline" if person.get("on") is False else "Do not disturb" if person.get("dnd") is True else
                  "Away" if person.get("afk") is True else "Online" if person.get("on") is True else "")
        char = _text(person.get("char"))
        realm = _text(person.get("realm"))
        subtitle = _join(f"{char}-{realm}" if char and realm else char, status, _member_bits(person),
                         _text(person.get("zone")) or _text(person.get("area")),
                         "Group leader" if _number(person.get("rank")) == 2 else "",
                         "You" if person.get("me") is True else "")
        detail = _lines(_join(_text(person.get("guild")), _text(person.get("rank"))),
                        _text(person.get("note")), _text(person.get("onote")))
        yield RoomRow(f"{tag or name}:{index}", tag or name, subtitle, detail)


@dataclass(frozen=True)
class _GroupFinder:
    browse: RoomSection
    results: tuple[tuple[RoomRow, tuple[int, ...]], ...]
    who: RoomSection
    listed: bool | None
    listing_activities: tuple[int, ...]
    draft_activities: tuple[int, ...]
    message: str


def _group_finder(doc):
    search, listing, who, draft = (_object(doc.get(k)) for k in ("search", "me", "who", "draft"))
    results = []
    for item in _rows(search.get("res"), 40):
        if not (key := _number(item.get("id"), 1)):
            continue
        title = _text(item.get("leader")) or f"Listing {key}"
        subtitle = _join(_stat("Members:", item.get("n")), _member_bits(item),
                         "Your listing" if item.get("self") is True else "",
                         "Delisted" if item.get("del") is True else "",
                         "New players welcome" if item.get("npf") is True else "")
        members = tuple(_join(_text(m.get("n")), _member_bits(m)) for m in _rows(item.get("mem"), 40))
        results.append((RoomRow(str(key), title, subtitle, _lines(*members)), _activity_ids(item.get("acts"))))
    search_status = {"searching": "WoW is searching.", "idle": "Use Group Finder in WoW to search.",
                     "failed": "The search failed in WoW.", "error": "The search failed in WoW.",
                     "timeout": "The search timed out in WoW.", "done": ""}.get(_text(search.get("st")), "")
    why = _text(search.get("why"))
    total = _number(search.get("total"))
    summary = f"Showing {len(results)} of {total} results." if total is not None and total > len(results) else ""
    browse = RoomSection("browse", "Browse", message=_join(search_status, why, summary))
    who_message = "Use Who in WoW to request results." if who.get("none") is True else ""
    who_total = _number(who.get("total"))
    who_rows = tuple(_people(who.get("list"), 50))
    if who_total is not None and who_total > len(who_rows):
        who_message = f"Showing {len(who_rows)} of {who_total} players."
    if doc.get("on") is False:
        message = "Group Finder is disabled in WoW."
    elif doc.get("prem") is False or doc.get("can") is False:
        message = _text(doc.get("cannot")) or "Premade Group Finder is unavailable."
    else:
        message = ""
    on = listing.get("on")
    return _GroupFinder(browse, tuple(results), RoomSection("who", "Who", who_rows, who_message),
                        on if type(on) is bool else None, _activity_ids(listing.get("acts")),
                        _activity_ids(draft.get("acts")), message)


def _social(part, doc):
    title = {"friends": "Friends", "guild": "Guild", "group": "Party / Raid", "ignore": "Ignore"}[part]
    if doc.get("failed") is True:
        return RoomSection(part, title, message="WoW could not read this list.")
    if part == "guild" and doc.get("inGuild") is False:
        return RoomSection(part, title, message="You are not in a guild.")
    if part == "guild" and doc.get("hidden") is True:
        return RoomSection(part, title, message="WoW is hiding the guild roster.")
    if part == "group" and doc.get("kind") == "none":
        return RoomSection(part, title, message="You are not in a party or raid.")
    limit = {"friends": 100, "guild": 600, "group": 40, "ignore": 100}[part]
    rows = tuple(_people(doc.get("list"), limit))
    message = ""
    if part == "friends":
        rows = tuple(_people(doc.get("bn"), 200)) + rows
    elif part == "guild":
        cut = _stat("Other members not sent:", doc.get("cut"))
        message = _lines(_join(_text(doc.get("name")), _text(doc.get("rank")), cut), _text(doc.get("motd"), 1000))
    elif part == "group":
        message = {"raid": "Raid", "party": "Party"}.get(_text(doc.get("kind")), "")
    return RoomSection(part, title, rows, message)


def _macros(doc):
    if doc.get("off") is True:
        return RoomState(message="Macros are disabled in WoW.")
    if doc.get("ready") is not True:
        return RoomState(message="WoW has not loaded the macros yet.")
    active = "c" if doc.get("tab") == "c" else "g"
    counts = _object(doc.get("cnt"))
    selection = _number(doc.get("cur"), 0, 23)
    macro = _object(doc.get("mac"))
    name = _text(macro.get("n"))
    body = "\n".join(_text(line, 255, code=True) for line in _list(macro.get("lines"), 256) if isinstance(line, str))
    macros = []
    attached = False
    for index, cell in enumerate(_list(doc.get("cells"), 24)):
        cell = _object(cell)
        if cell.get("plus") is True or not (title := _text(cell.get("n"))):
            continue
        selected = selection == index
        preview = bool(selected and title == name)
        attached |= preview
        macros.append(RoomRow(str(index), title, "Locked" if cell.get("lk") is True else "",
                              (body or "Empty macro") if preview else "", _number(cell.get("i"), 1), selected))
    if name and not attached:
        macros.append(RoomRow("preview", name, _join("Selected in WoW", "Locked" if macro.get("lk") is True else ""),
                              body or "Empty macro", _number(macro.get("i"), 1), True))
    sections = []
    for key, title in (("g", "General"), ("c", _text(doc.get("me")) or "Character")):
        count = _object(counts.get(key))
        slots = _fraction(count.get("n"), count.get("max"))
        slots = f"Macro slots: {slots}" if slots else ""
        page, pages = _number(doc.get("page"), 1), _number(doc.get("pages"), 1)
        note = _join(slots, f"WoW page {page} of {pages}" if key == active and page and pages else "")
        if key != active:
            note = _join(note, "WoW has not sent this tab's macros.")
        elif not macros:
            note = _join(note, "No macros were reported for this view.")
        sections.append(RoomSection(key, title, tuple(macros) if key == active else (), note))
    return RoomState(tuple(sections), initial_section=active)


# WowCompanionCalendar c15 and Android CalendarModel at 91c027c06.
_CALENDAR_MONTHS = ("January", "February", "March", "April", "May", "June", "July", "August",
                    "September", "October", "November", "December")
_CALENDAR_WEEKDAYS = ("Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday")
_CALENDAR_STATUS = ("Invited", "Accepted", "Declined", "Confirmed", "Out", "Standby",
                    "Signed Up", "Not Signed Up", "Tentative")
_CALENDAR_KINDS = ("Raid", "Dungeon", "PvP", "Meeting", "Other")
_CALENDAR_PLAYER = {"PLAYER", "GUILD_EVENT", "COMMUNITY_EVENT", "GUILD_ANNOUNCEMENT"}
_CALENDAR_ACTIONS = (("acc", "ACCEPT", "Accept"), ("ten", "CALENDAR_VIEW_EVENT_TENTATIVE", "Tentative"),
                     ("dec", "DECLINE", "Decline"), ("sig", "CALENDAR_SIGNUP", "Sign Up"),
                     ("rem", "CALENDAR_VIEW_EVENT_REMOVE", "Remove"))
_CALENDAR_FORMAT = re.compile(r"%%|%(?:([1-9])\$)?(s|d|02d)")


def _calendar_format(template, args):
    position = 0

    def substitute(match):
        nonlocal position
        if match[0] == "%%":
            return "%"
        index = int(match[1]) - 1 if match[1] else position
        position += match[1] is None
        value = args[index]
        if match[2] == "s":
            return str(value)
        return format(value, "02d" if match[2] == "02d" else "d")

    try:
        return _CALENDAR_FORMAT.sub(substitute, template)
    except (IndexError, ValueError):
        return ""


def _calendar_text(value, limit=256):
    return _text(value.replace("|n", "\n") if isinstance(value, str) else value, limit)


def _calendar_date(obj, day):
    y, m = _number(obj.get("y"), 2, 9998), _number(obj.get("m"), 1, 12)
    if y is None or m is None or day is None or day > monthrange(y, m)[1]:
        return None
    return date(y, m, day)


def _calendar_time(value):
    obj = _object(value)
    day = _calendar_date(obj, _number(obj.get("d"), 1, 31))
    if day is None:
        return None
    return datetime(day.year, day.month, day.day, _number(obj.get("h"), 0, 23) or 0,
                    _number(obj.get("mi"), 0, 59) or 0)


def _calendar_clock(state, time):
    if time is None:
        return ""
    if state.military:
        return state.format("TIMEMANAGER_TICKER_24HOUR", "%02d:%02d", time.hour, time.minute)
    am_pm = state.word("TIMEMANAGER_AM", "AM") if time.hour < 12 else state.word("TIMEMANAGER_PM", "PM")
    return state.format("TIMEMANAGER_TICKER_12HOUR", "%d:%02d", time.hour % 12 or 12, time.minute) + " " + am_pm


def _calendar_short_date(state, time):
    return state.format("SHORTDATENOYEAR", "%2$d/%1$02d", time.day, time.month)


def _calendar_status(state, status):
    index = _number(status, 0, len(_CALENDAR_STATUS) - 1)
    if index is None:
        return ""
    name = _CALENDAR_STATUS[index]
    key = "NOT_SIGNEDUP" if index == 7 else name.replace(" ", "").upper()
    return state.word("CALENDAR_STATUS_" + key, name)


def _calendar_invited_by(state, raw, kind, me):
    by = _calendar_text(raw.get("by"))
    if by and by == me:
        key, label = {
            "GUILD_EVENT": ("CALENDAR_GUILDEVENT_INVITEDBY_YOURSELF", "This is your guild event"),
            "COMMUNITY_EVENT": ("CALENDAR_COMMUNITYEVENT_INVITEDBY_YOURSELF", "This is your community event"),
            "GUILD_ANNOUNCEMENT": ("CALENDAR_ANNOUNCEMENT_CREATEDBY_YOURSELF", "This is your announcement"),
        }.get(kind, ("CALENDAR_EVENT_INVITEDBY_YOURSELF", "This is your event"))
        return state.word(key, label)
    if kind in ("GUILD_EVENT", "COMMUNITY_EVENT") and raw.get("it") == 1:
        status = _calendar_status(state, raw.get("inv"))
        return (state.format("CALENDAR_SIGNEDUP_FOR_GUILDEVENT_WITH_STATUS", "Signed up (%s)", status)
                if raw.get("inv") not in (6, 7) and status else status)
    if by:
        if kind == "GUILD_ANNOUNCEMENT":
            return state.format("CALENDAR_ANNOUNCEMENT_CREATEDBY_PLAYER", "Created by %s", by)
        return state.format("CALENDAR_EVENT_INVITEDBY_PLAYER", "Invited by %s", by)
    return ""


def _calendar_event(state, raw, doc, title, kind, start, end, byline):
    key = _calendar_text(raw.get("k"))
    event_id = _number(raw.get("id"), 0, 2**64 - 1)
    identity = (kind, key) if key else (kind, event_id, title, start)
    icon = _number(raw.get("icon"), 1)
    details = []
    actions = ()
    if kind == "HOLIDAY":
        holiday = _object(_object(doc.get("hol")).get(str(event_id)))
        title = _calendar_text(holiday.get("name")) or title
        desc = _calendar_text(holiday.get("desc"), 2000)
        if desc:
            details.append(desc)
        begins_ends = state.word("CALENDAR_HOLIDAYFRAME_BEGINSENDS", "").split("\n")
        labels = [s.partition("%")[0].strip() for s in begins_ends if "%" in s and not s.startswith("%")]
        for time, label in zip((start, end), labels if len(labels) == 2 else ("Begins:", "Ends:")):
            if time:
                details.append(f"{label} {_calendar_short_date(state, time)}  {_calendar_clock(state, time)}")
        icon = _number(holiday.get("tex"), 1) or icon
    elif kind in ("RAID_LOCKOUT", "RAID_RESET"):
        if start:
            reset = kind == "RAID_RESET"
            details.append(state.format(
                "CALENDAR_RAID_RESET_DESCRIPTION" if reset else "CALENDAR_RAID_LOCKOUT_DESCRIPTION",
                "%s resets at %s." if reset else "Your %s instance unlocks at %s.", title, _calendar_clock(state, start)))
    else:
        page = _object(_object(doc.get("det")).get(key))
        dungeon = _object(page.get("dun"))
        icon = _number(dungeon.get("icon"), 1) or icon
        event_type = _number(page.get("et", raw.get("et")), 0, len(_CALENDAR_KINDS) - 1)
        type_name = _CALENDAR_KINDS[event_type] if event_type is not None else ""
        if type_name:
            type_name = state.word("CALENDAR_TYPE_" + type_name.upper(), type_name)
        venue = _calendar_text(dungeon.get("t"))
        if type_name and venue:
            details.append(state.format("CALENDAR_VIEW_EVENTTYPE", "%s - %s", type_name, venue))
        elif type_name or venue:
            details.append(type_name or venue)
        if start:
            details.append(_join(state.full_date(start), _calendar_clock(state, start)))
        details.extend(filter(None, (byline, _calendar_status(state, raw.get("inv")) if kind in _CALENDAR_PLAYER else "",
                                     _calendar_text(page.get("desc"), 2000))))
        if kind in _CALENDAR_PLAYER and kind != "GUILD_ANNOUNCEMENT":
            if not page:
                details.append(state.word("RETRIEVING_INVITE_LIST", "Retrieving invite list"))
            for invite in _rows(page.get("inv"), 100):
                name = _calendar_text(invite.get("n")) or "?"
                role = _calendar_text(invite.get("mod"))
                if role in ("CREATOR", "MODERATOR"):
                    name = state.format("CALENDAR_INVITELIST_" + role + "NAME", f"%s ({role.title()})", name)
                details.append(_join(name, _calendar_status(state, invite.get("s"))))
        if raw.get("lock") is True:
            title = state.format("CALENDAR_VIEW_EVENTTITLE_LOCKED", "%s (Locked)", title)
        offered = _object(raw.get("ans"))
        actions = tuple(state.word(label, fallback) for op, label, fallback in _CALENDAR_ACTIONS
                        if _number(offered.get(op), 1, 38) is not None)
    return CalendarEvent(identity, title, tuple(details), icon, actions)


def _calendar_month(state, raw_month, doc, month):
    days = _number(raw_month.get("n"), 1, monthrange(month.year, month.month)[1])
    if days is None:
        return None
    weekday = _number(raw_month.get("wd1"), 1, 7) or ((month.weekday() + 1) % 7 + 1)
    entries = [[] for _ in range(days)]
    ongoing = [[] for _ in range(days)]
    banners = [[] for _ in range(days)]
    invitations = [False] * days
    me = _calendar_text(doc.get("me"))
    for raw in _rows(raw_month.get("ev"), days * 60):
        if not (title := _calendar_text(raw.get("t"))) or not (kind := _calendar_text(raw.get("ct"))):
            continue
        start, end = _calendar_time(raw.get("st")), _calendar_time(raw.get("en"))
        byline = _calendar_invited_by(state, raw, kind, me) if kind in _CALENDAR_PLAYER else ""
        if kind in ("RAID_LOCKOUT", "RAID_RESET") and (difficulty := _calendar_text(raw.get("diff"))):
            title = state.format("DUNGEON_NAME_WITH_DIFFICULTY", "%s (%s)", title, difficulty)
        event = _calendar_event(state, raw, doc, title, kind, start, end, byline)
        for ref in _list(raw.get("on"), days):
            if not isinstance(ref, list) or len(ref) < 4:
                continue
            day, index = _number(ref[0], 1, days), _number(ref[1], 1, 60)
            if day is None or index is None:
                continue
            slot = day - 1
            seq, picture = ref[2], _number(ref[3], 1)
            if kind == "HOLIDAY":
                banner = picture if _number(raw.get("nSeq"), 3) and raw.get("nb") is not True else None
                banners[slot].append((index, banner))
            if seq == "ONGOING":
                span = (state.format("CALENDAR_TOOLTIP_DATE_RANGE", "%s - %s", _calendar_short_date(state, start),
                                     _calendar_short_date(state, end)) if start and end else "")
                ongoing[slot].append((start.date() if start else date.min, CalendarEntry(event, title, span, picture)))
                continue
            if seq == "END" and raw.get("ne") is True:
                continue
            label = title
            if kind == "HOLIDAY" and seq in ("START", "END"):
                label = state.format(f"CALENDAR_EVENTNAME_FORMAT_{seq}", "%s Begins" if seq == "START" else "%s Ends", title)
            elif kind in ("RAID_LOCKOUT", "RAID_RESET"):
                label = state.format(f"CALENDAR_EVENTNAME_FORMAT_{kind}", "%s Resets" if kind == "RAID_RESET" else "%s Unlocks", title)
            time = end if seq == "END" else start
            subtitle = _join(_calendar_clock(state, time), byline)
            icon = picture or (_number(raw.get("icon"), 1) if kind in _CALENDAR_PLAYER else None)
            entries[slot].append((index, time.hour if time else 0, time.minute if time else 0,
                                  CalendarEntry(event, label, subtitle, icon)))
            invitations[slot] |= kind in _CALENDAR_PLAYER and kind != "GUILD_ANNOUNCEMENT" and _number(raw.get("inv"), 0, 0) == 0
    normalized = []
    for day_entries, day_ongoing, day_banners, invited in zip(entries, ongoing, banners, invitations):
        banner = min(day_banners, key=lambda x: x[0])[1] if day_banners else None
        marks = tuple(x[3].icon if x[3].icon != banner else None
                      for x in sorted(day_entries, key=lambda x: x[0])[:4])
        normalized.append(CalendarDay(
            tuple(x[3] for x in sorted(day_entries, key=lambda x: (x[1], x[2], x[0]))),
            tuple(x[1] for x in sorted(day_ongoing, key=lambda x: x[0])),
            marks, banner, invited))
    return CalendarMonth(month, weekday, tuple(normalized))


def _calendar(doc, previous):
    if doc.get("off") is True:
        return CalendarState(message="The calendar is switched off on this realm.")
    if doc.get("api") is False:
        return CalendarState(message="The calendar is unavailable in this WoW client.")
    now = _calendar_time(doc.get("now"))
    if doc.get("secret") is True:
        return replace(previous, today=now.date() if now else previous.today,
                       message="WoW has temporarily hidden the calendar. Showing the last available data." if previous.months
                       else "WoW has temporarily hidden the calendar.")
    words = _object(doc.get("str"))
    months = tuple(_calendar_text(s) for s in _list(words.get("months"), 12))
    weekdays = tuple(_calendar_text(s) for s in _list(words.get("weekdays"), 7))
    state = CalendarState(today=now.date() if now else None, first=_number(doc.get("first"), 1, 7) or 1,
                          words=MappingProxyType({k: _calendar_text(v, 512) for k, v in words.items() if isinstance(v, str)}),
                          month_names=months + ("",) * (12 - len(months)),
                          weekday_names=weekdays + ("",) * (7 - len(weekdays)), military=doc.get("mil") is True)
    received = {}
    for raw in _rows(doc.get("months"), 4):
        if (key := _calendar_date(raw, 1)) and (month := _calendar_month(state, raw, doc, key)):
            received[key] = month
    return replace(state, months=tuple(received[key] for key in sorted(received)),
                   message="" if received else state.message)


class RoomStore:
    """Accept decoded documents on the polling thread; snapshot values never change."""

    def __init__(self):
        self.clear()

    def clear(self) -> None:
        self._views = dict.fromkeys(ROOM_KEYS, _WAITING)
        self._views["calendar"] = _CALENDAR_WAITING
        self._logged_out = False
        self._tree = _WAITING
        self._tree_identity = None
        self._detail = None
        self._overview = None
        self._book = None
        self._finder = None
        self._catalogue = None
        self._social = {}
        self._social_message = ""

    def snapshot(self) -> Mapping[str, RoomState | CalendarState]:
        return MappingProxyType(self._views.copy())

    def accept(self, doc) -> None:
        doc = _object(doc)
        kind = doc.get("type")
        if not isinstance(kind, str):
            return
        if kind in ("hello", "bye"):
            self.clear()
            self._logged_out = kind == "bye"
        if self._logged_out:
            return
        if kind == "spells" and (book := _object(doc.get("s"))):
            if isinstance(book.get("lines"), list):
                self._views["spellbook"] = _spellbook(book)
        elif kind == "talents" and (tree := _object(doc.get("t"))):
            if tree.get("kind") != "class" and not isinstance(tree.get("nodes"), list) and tree.get("use") is not False:
                return
            identity = tuple(_number(tree.get(k), 1) for k in ("cfg", "tree", "g"))
            if identity != self._tree_identity or tree.get("use") is False:
                self._detail = None
            self._tree_identity = identity
            self._tree = _talents(tree)
            self._update_talents()
        elif kind == "talentsel" and (detail := _object(doc.get("sel"))):
            if detail.get("none") is True or _number(detail.get("id"), 1) is not None:
                self._detail = _talent_detail(doc)
                self._update_talents()
        elif kind == "prof" and (overview := _object(doc.get("p"))):
            if not isinstance(overview.get("list"), list):
                return
            self._overview = _profession_overview(overview)
            if self._book and self._book_identity() != self._active_profession():
                self._book = None
            self._update_professions()
        elif kind == "profrec" and (book := _recipe_book(_object(doc.get("p")))):
            self._book = book
            self._update_professions()
        elif kind == "gfcat" and isinstance((catalogue := _object(doc.get("c"))).get("cats"), list):
            self._catalogue = _catalogue(catalogue)
            self._update_finder()
        elif kind == "gf" and (finder := _object(doc.get("g"))):
            if any(isinstance(finder.get(k), dict) for k in ("search", "me", "who")) or type(finder.get("on")) is bool:
                self._finder = _group_finder(finder)
                self._update_finder()
        elif kind == "social" and (part := _text(doc.get("k"))) and (data := _object(doc.get("s"))):
            self._update_social(part, data)
        elif kind == "macros" and (macros := _object(doc.get("m"))):
            if macros.get("tab") in ("g", "c") or any(type(macros.get(k)) is bool for k in ("ready", "off")):
                self._views["macros"] = _macros(macros)
        elif kind == "calendar" and (calendar := _object(doc.get("c"))):
            if isinstance(calendar.get("months"), list) or any(type(calendar.get(k)) is bool for k in ("api", "off", "secret")):
                self._views["calendar"] = _calendar(calendar, self._views["calendar"])

    def _update_talents(self):
        if self._detail:
            node, school, detail = self._detail
            target = next((section for section in self._tree.sections
                           if (school is None or section.key == f"school:{school}")
                           and any(row.key == node for row in section.rows)), None)
            if target:
                rows = tuple(replace(row, detail=detail, highlighted=True) if row.key == node else row for row in target.rows)
                self._views["talents"] = replace(self._tree, sections=tuple(
                    replace(s, rows=rows) if s is target else s for s in self._tree.sections))
                return
            self._detail = None
        self._views["talents"] = self._tree

    def _active_profession(self):
        overview = self._overview
        return overview.owner, overview.active, overview.foreign

    def _book_identity(self):
        book = self._book
        return book.owner, book.profession, book.foreign

    def _update_professions(self):
        if not (overview := self._overview):
            return
        sections = [overview.section]
        message = "Open a profession in WoW to receive its recipes."
        if overview.active is not None:
            if self._book and self._book_identity() == self._active_profession():
                section = self._book.section
                rows = tuple(replace(row, highlighted=True) if row.key == overview.selected else row for row in section.rows)
                sections.append(replace(section, rows=rows, message=_join(section.message, "No learned recipes reported." if not rows else "")))
                message = ""
            else:
                message = _join(overview.name, "Waiting for WoW to send the open recipe book.")
        self._views["professions"] = RoomState(tuple(sections), message)

    def _update_finder(self):
        finder, catalogue = self._finder, self._catalogue
        if not finder:
            self._views["groupfinder"] = RoomState((RoomSection("listing", "Listing", catalogue.categories),),
                                                    "Waiting for WoW's Group Finder state.")
            return
        names = catalogue.activities if catalogue else {}

        def activities(ids):
            return ", ".join(names.get(aid, f"Activity {aid}") for aid in ids)

        browse = replace(finder.browse, rows=tuple(replace(row, detail=_lines(activities(ids), row.detail))
                                                   for row, ids in finder.results))
        listing = ("Your listing is active." if finder.listed is True else
                   "No active listing." if finder.listed is False else "")
        listing = _lines(listing, activities(finder.listing_activities),
                         f"Draft: {draft}" if (draft := activities(finder.draft_activities)) else "")
        sections = (RoomSection("listing", "Listing", catalogue.categories if catalogue else (), listing), browse, finder.who)
        self._views["groupfinder"] = RoomState(sections, finder.message)

    def _update_social(self, part, data):
        parts = ("friends", "guild", "group", "ignore")
        if part == "me":
            self._social_message = "WoW reports a chat messaging lockdown." if data.get("lock") is True else ""
        elif part in parts and (data.get("failed") is True or type(data.get("inGuild")) is bool
                                or data.get("kind") in ("none", "party", "raid")
                                or isinstance(data.get("list"), list) or isinstance(data.get("bn"), list)):
            self._social[part] = _social(part, data)
        else:
            return
        titles = ("Friends", "Guild", "Party / Raid", "Ignore")
        sections = tuple(self._social.get(key, RoomSection(key, title, message="Waiting for this list from WoW."))
                         for key, title in zip(parts, titles))
        self._views["social"] = RoomState(sections, self._social_message)


def open_room(title, key, *, icon_lookup=None):
    """Build an embeddable GTK4 room; call its update(snapshot) on the GTK thread.

    If provided, icon_lookup resolves a WoW file ID to a GdkPixbuf.Pixbuf or None.
    """
    if key not in ROOM_KEYS:
        raise ValueError(f"Unknown room: {key}")
    if key == "calendar":
        if __package__:
            from .calendar_view import CalendarView
        else:
            from calendar_view import CalendarView
        return CalendarView(None, None)

    import gi
    gi.require_version("Gtk", "4.0")
    gi.require_version("Gdk", "4.0")
    from gi.repository import Gdk, Gtk, Pango

    def label(text="", css=None):
        widget = Gtk.Label(label=text, xalign=0, wrap=True, wrap_mode=Pango.WrapMode.WORD_CHAR)
        if css:
            widget.add_css_class(css)
        return widget

    def content(section):
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        if section.message or not section.rows:
            box.append(label(section.message or "No entries were reported.", "home-location"))
        for row in section.rows:
            tile = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            tile.add_css_class("home-row")
            if row.highlighted:
                tile.add_css_class("home-picked")
            if icon_lookup and row.icon and (icon := icon_lookup(row.icon)) is not None:
                image = Gtk.Image.new_from_paintable(Gdk.Texture.new_for_pixbuf(icon))
                image.set_pixel_size(28)
                tile.append(image)
            text = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2, hexpand=True)
            text.append(label(row.title))
            if row.subtitle:
                text.append(label(row.subtitle, "dim-label"))
            if row.detail:
                detail = label(row.detail)
                detail.set_selectable(True)
                expander = Gtk.Expander(label="Details", child=detail)
                text.append(expander)
            tile.append(text)
            box.append(tile)
        return box

    class RoomView(Gtk.Box):
        def __init__(self):
            super().__init__(orientation=Gtk.Orientation.VERTICAL, spacing=6, vexpand=True)
            self.add_css_class("ds-panel")
            self.add_css_class("home-room")
            self.append(label(title, "home-room-title"))
            self.append(label("Read only · Use WoW for game actions.", "dim-label"))
            self.message = label()
            self.append(self.message)
            self.tabs = Gtk.Notebook(scrollable=True, vexpand=True)
            self.append(self.tabs)
            self.state = None
            self.update({})

        def update(self, snapshot):
            state = snapshot.get(key, _WAITING)
            if state == self.state:
                return
            self.message.set_text(state.message)
            self.message.set_visible(bool(state.message))
            self.tabs.set_visible(bool(state.sections))
            previous = self.state.sections if self.state else ()
            current = self.tabs.get_current_page()
            if tuple(s.key for s in previous) == tuple(s.key for s in state.sections):
                for index, (old, section) in enumerate(zip(previous, state.sections)):
                    if section != old:
                        scroll = self.tabs.get_nth_page(index)
                        self.tabs.get_tab_label(scroll).set_text(section.title)
                        scroll.set_child(content(section))
            else:
                current_key = previous[current].key if 0 <= current < len(previous) else state.initial_section
                while self.tabs.get_n_pages():
                    self.tabs.remove_page(-1)
                for section in state.sections:
                    scroll = Gtk.ScrolledWindow(hscrollbar_policy=Gtk.PolicyType.NEVER)
                    scroll.set_child(content(section))
                    self.tabs.append_page(scroll, Gtk.Label(label=section.title))
                for index, section in enumerate(state.sections):
                    if section.key == current_key:
                        self.tabs.set_current_page(index)
                        break
            self.state = state

    return RoomView()
