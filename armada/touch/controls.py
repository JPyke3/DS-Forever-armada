from dataclasses import dataclass
from datetime import datetime
from enum import Enum
import re
from threading import Lock
from time import monotonic, time

if __package__ == "touch":
    from companion import WcbAssembler
else:
    from ..companion import WcbAssembler


class Refused(RuntimeError):
    pass


class Action(Enum):
    SHOW_PLAYER = ("PLAYER_SHOW", 0)
    HIDE_PLAYER = ("PLAYER_HIDE", 1)
    SHOW_TARGET = ("TARGET_SHOW", 2)
    HIDE_TARGET = ("TARGET_HIDE", 3)


@dataclass(frozen=True)
class Aim:
    width: int
    height: int
    left: float
    top: float
    right: float
    bottom: float


LOG_TIME = re.compile(rb"^(\d{1,2})/(\d{1,2}) +(\d\d):(\d\d):(\d\d)\.(\d{3}) +\[N\]\[Lua\] +WCB1\|")
FRESH_SECONDS = 20
COOLDOWN_SECONDS = 0.30


def _stamp(line, now):
    match = LOG_TIME.match(line)
    if match is None:
        return None
    month, day, hour, minute, second, ms = map(int, match.groups())
    year = datetime.fromtimestamp(now).year
    times = []
    for candidate in (year - 1, year, year + 1):
        try:
            times.append(datetime(candidate, month, day, hour, minute, second, ms * 1000).timestamp())
        except (ValueError, OverflowError, OSError):
            continue
    return min(times, key=lambda t: abs(t - now), default=None)


class _StampedWcb(WcbAssembler):
    def _line(self, raw):
        doc = super()._line(raw)
        return None if doc is None else (doc, raw)


def _object(obj, key):
    value = obj.get(key)
    return value if isinstance(value, dict) else {}


def _integer(n, first, last):
    return type(n) is int and first <= n <= last


def _number(n, first, last):
    return type(n) in (int, float) and first <= n <= last


def _aim(hub, action):
    pad, sw = _object(hub, "pad"), _object(hub, "sw")
    if hub.get("typing") is not False or hub.get("combat") is not False:
        raise Refused("WoW is typing or in combat")
    row = "uisw"
    key, col = action.value
    cols = _object(sw, "cols")
    if sw.get("row") != row or not _integer(cols.get(key), col, col):
        raise Refused("WoW did not advertise this control")
    rows, sizes = _object(pad, "rows"), _object(pad, "sizes")
    index, size, total = rows.get(row), sizes.get(row), pad.get("cols")
    if (pad.get("v") != "pad27" or not _integer(index, 0, 55)
            or not _integer(total, 1, 40) or not _integer(size, col + 1, total)
            or sum(type(other) is int and other == index for other in rows.values()) != 1):
        raise Refused("WoW did not publish a unique TapPad cell")
    pw, ph = pad.get("pw"), pad.get("ph")
    if not _integer(pw, 100, 16384) or not _integer(ph, 100, 16384):
        raise Refused("WoW published invalid screen dimensions")
    x, y, cw, ch, popup = (pad.get(k) for k in ("x", "y", "cw", "ch", "popupTop"))
    if not all((_number(x, 0, pw), _number(y, 0, ph), _number(cw, 2, pw),
                _number(ch, 2, ph), _number(popup, 0, ph))):
        raise Refused("WoW published invalid TapPad geometry")
    offsets = _object(pad, "off")
    if "off" in pad and not isinstance(pad["off"], dict):
        raise Refused("WoW published invalid TapPad offsets")
    top = offsets.get(row, y + index * ch)
    left = x + col * cw
    if not _number(top, 0, ph) or top + ch > popup or left + cw > pw:
        raise Refused("TapPad cell is outside its safe band")
    return Aim(pw, ph, left, top, left + cw, top + ch)


class Controls:
    """Feed this instance the selected game's LogRead values before calling press from a button."""

    def __init__(self, transport, *, clock=time, steady=monotonic):
        self._transport = transport
        self._clock = clock
        self._steady = steady
        self._started = clock()
        self._lock = Lock()
        self._press = Lock()
        self._next = float("-inf")
        self._wcb = _StampedWcb()
        self._hub = None
        self._logged_out = False

    def observe(self, read):
        with self._lock:
            now = self._clock()
            if read.restarted:
                self._wcb = _StampedWcb(read.skip_line)
                self._hub = None
                self._logged_out = False
            if read.status:
                self._hub = None
                return
            gaps = self._wcb.gaps
            for doc, line in self._wcb.feed(read.data):
                if self._wcb.gaps != gaps:
                    self._hub = None
                    gaps = self._wcb.gaps
                stamp = _stamp(line, now)
                kind = doc.get("type")
                if kind in ("hello", "bye"):
                    self._hub = None
                    self._logged_out = kind == "bye"
                elif kind == "hub":
                    self._hub = None
                    if (not self._logged_out and stamp is not None and self._started <= stamp <= now
                            and now - stamp < FRESH_SECONDS):
                        self._hub = stamp, self._steady() + FRESH_SECONDS - (now - stamp), _object(doc, "hub")
            if self._wcb.gaps != gaps:
                self._hub = None

    def press(self, action):
        """Post one click or raise Refused. A post is not a game acknowledgement."""
        if not isinstance(action, Action) or not self._press.acquire(blocking=False):
            raise Refused("Unknown control or touch transport is busy")
        try:
            with self._lock:
                now, steady = self._clock(), self._steady()
                if self._hub is None:
                    raise Refused("Waiting for fresh WoW TapPad data")
                stamp, expires, hub = self._hub
                if steady >= expires or not 0 <= now - stamp < FRESH_SECONDS:
                    raise Refused("Waiting for fresh WoW TapPad data")
                aim = _aim(hub, action)
                if steady < self._next:
                    raise Refused("Touch transport is cooling down")
                self._next = steady + COOLDOWN_SECONDS
            self._transport.post(aim, stamp, min(now + 1, now + expires - steady, stamp + FRESH_SECONDS))
        finally:
            self._press.release()
