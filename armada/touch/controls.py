from dataclasses import dataclass
from datetime import datetime
from enum import Enum
import re
import sys
from threading import Lock, Thread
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
POST_SECONDS = 3
HUD_SETTLE_SECONDS = 3
HUD_REPLY_SECONDS = 20
HUD_CLOSE_SECONDS = 2 * HUD_REPLY_SECONDS + POST_SECONDS
HUD_BIT = 1


@dataclass
class HudAttempt:
    hidden: bool
    count: int
    reply_by: float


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


def _aim(hub, row, col):
    pad = _object(hub, "pad")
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


def _hud_mask(hub):
    """Read Hub.lua's five-bit layout and its split HUD state."""
    hs, pad = _object(hub, "hs"), _object(hub, "pad")
    if (hub.get("row") != "ui" or not _integer(_object(pad, "rows").get("ui"), 1, 1)
            or not _integer(_object(pad, "sizes").get("ui"), 32, 40)
            or hs.get("v") != "hs2" or "c" in hs
            or type(hs.get("ch", False)) is not bool
            or hub.get("pending") is not False):
        return None
    elements = hub.get("els")
    if not isinstance(elements, list) or not 1 <= len(elements) <= 5:
        return None
    bits = set()
    mask = 0
    hud = False
    for element in elements:
        if not isinstance(element, dict):
            return None
        bit, hidden = element.get("bit"), element.get("hidden")
        if not _integer(bit, 0, 4) or bit in bits or type(hidden) is not bool:
            return None
        bits.add(bit)
        if element.get("id") == "hud":
            if bit != HUD_BIT or hidden != hs.get("ch", False):
                return None
            hud = True
        if hidden:
            mask |= 1 << bit
    want = hub.get("want", mask)
    # A layout tap reapplies all five bits. Wait until the other elements have settled.
    if not hud or not _integer(want, 0, 31) or (want ^ mask) & ~(1 << HUD_BIT):
        return None
    return mask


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
        self._boot = None
        self._hud_attempt = None
        self._loading = False
        self._settled_at = float("-inf")

    def _clear_pad(self):
        self._hub = None
        self._loading = False
        self._settled_at = float("-inf")

    def observe(self, read):
        with self._lock:
            now = self._clock()
            if read.restarted:
                self._wcb = _StampedWcb(read.skip_line)
                self._clear_pad()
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
                    self._clear_pad()
                    self._logged_out = kind == "bye"
                    if self._logged_out and doc.get("boot") == self._boot:
                        self._hud_attempt = None
                    if kind == "hello" and stamp is not None and self._started <= stamp <= now:
                        self._settled_at = self._steady() + HUD_SETTLE_SECONDS
                elif kind == "load" and type(doc.get("on")) is bool:
                    self._loading = doc["on"]
                    self._hub = None
                    if not self._loading and stamp is not None and self._started <= stamp <= now:
                        self._settled_at = self._steady() + HUD_SETTLE_SECONDS
                elif kind == "hub":
                    self._hub = None
                    if (not self._logged_out and stamp is not None and self._started <= stamp <= now
                            and now - stamp < FRESH_SECONDS):
                        hub = _object(doc, "hub")
                        boot = hub.get("boot")
                        if _integer(boot, 0, 2**30 - 1) and self._boot != boot:
                            self._boot = boot
                            self._hud_attempt = None
                        self._hub = stamp, self._steady() + FRESH_SECONDS - (now - stamp), hub
            if self._wcb.gaps != gaps:
                self._hub = None

    def _fresh_hub(self, now, steady):
        if self._hub is not None and not self._loading:
            stamp, expires, hub = self._hub
            if steady < expires and 0 <= now - stamp < FRESH_SECONDS:
                return stamp, min(now + POST_SECONDS, now + expires - steady, stamp + FRESH_SECONDS), hub
        raise Refused("Waiting for fresh WoW TapPad data")

    def press(self, action):
        """Post one click or raise Refused. A post is not a game acknowledgement."""
        if not isinstance(action, Action) or not self._press.acquire(blocking=False):
            raise Refused("Unknown control or touch transport is busy")
        try:
            with self._lock:
                now, steady = self._clock(), self._steady()
                stamp, deadline, hub = self._fresh_hub(now, steady)
                key, col = action.value
                sw = _object(hub, "sw")
                if hub.get("typing") is not False or hub.get("combat") is not False:
                    raise Refused("WoW is typing or in combat")
                if sw.get("row") != "uisw" or not _integer(_object(sw, "cols").get(key), col, col):
                    raise Refused("WoW did not advertise this control")
                aim = _aim(hub, "uisw", col)
                if steady < self._next:
                    raise Refused("Touch transport is cooling down")
                self._next = steady + COOLDOWN_SECONDS
            self._transport.post(aim, stamp, deadline)
        finally:
            self._press.release()

    def sync_hud(self, hide):
        """Match the controller HUD to the lower display, with one retry per transition."""
        with self._lock:
            attempt = self._hud_attempt
            if not hide and attempt is None:
                return True
            now, steady = self._clock(), self._steady()
            if steady < self._settled_at or self._press.locked():
                return False
            try:
                stamp, deadline, hub = self._fresh_hub(now, steady)
                mask = _hud_mask(hub)
                if mask is None or hub.get("boot") != self._boot or self._boot is None:
                    return False
                bit = 1 << HUD_BIT
                hidden = bool(mask & bit)
                # Let a posted change land before sending its opposite or retrying.
                if attempt and hidden != attempt.hidden and steady < attempt.reply_by:
                    return False
                if hidden == hide:
                    if not hide:
                        self._hud_attempt = None
                    return True
                retries = attempt.count if attempt and attempt.hidden == hide else 0
                if retries >= 2 or steady < self._next:
                    return False
                col = mask | bit if hide else mask & ~bit
                # Hub.lua's HUD bit changes alpha and its layout click works while typing.
                aim = _aim(hub, "ui", col)
            except Refused:
                return False
            if not self._press.acquire(blocking=False):
                return False
            self._hud_attempt = HudAttempt(hide, retries + 1, steady + HUD_REPLY_SECONDS)
            self._next = steady + COOLDOWN_SECONDS
            Thread(target=self._post_hud, args=(aim, stamp, deadline), daemon=True).start()
            return False

    def _post_hud(self, aim, stamp, deadline):
        try:
            self._transport.post(aim, stamp, deadline)
        except Refused as exc:
            print(f"DS Forever controller HUD: {exc}", file=sys.stderr)
        finally:
            self._press.release()
