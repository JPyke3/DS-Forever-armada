"""Battle.net challenge, navigation and single-use redirect policy from ForeverGo."""

import re
from urllib.parse import unquote_plus


BLIZZARD = ("battle.net", "blizzard.com", "battlenet.com.cn", "blizzard.cn")
PROVIDERS = {
    "accounts.google.com", "accounts.youtube.com", "gds.google.com",
    "appleid.apple.com", "idmsa.apple.com", "discord.com",
    "facebook.com", "www.facebook.com", "m.facebook.com",
    "login.live.com", "login.microsoftonline.com", "account.live.com",
    "accounts.nintendo.com", "ca.account.sony.com", "my.account.sony.com",
    "auth.api.sonyentertainmentnetwork.com", "steamcommunity.com", "login.steampowered.com",
}
HTTPS = re.compile(r"https://([a-z0-9.-]+)(?::443)?(?:[/?#].*)?", re.I | re.ASCII)
CALLBACK = re.compile(r"http://localhost:0/?\?([^#;]+)", re.I | re.ASCII)


def _valid(url):
    return (len(url) <= 16384 and url.isascii() and url.isprintable()
            and not re.search(r"[ \\]|%(?![0-9a-fA-F]{2})", url))


def origin(url, *, initial=False):
    match = HTTPS.fullmatch(url) if _valid(url) else None
    if not match or (initial and "#" in url):
        return None
    host = match[1].lower()
    if len(host) > 253 or any(not label or len(label) > 63 or label.startswith("-") or label.endswith("-")
                             for label in host.split(".")):
        return None
    domains = ("battle.net",) if initial else BLIZZARD
    if any(host == d or host.endswith("." + d) for d in domains) or (not initial and host in PROVIDERS):
        return "https://" + host
    return None


def navigation_allowed(url):
    return url == "about:blank" or bool(origin(url) or (_valid(url) and CALLBACK.fullmatch(url)))


def ticket(url):
    match = CALLBACK.fullmatch(url) if _valid(url) else None
    if not match:
        return None
    result = None
    for field in match[1].split("&"):
        key, _, raw = field.partition("=")
        if unquote_plus(key) != "ST":
            continue
        if key != "ST" or result is not None:
            return None
        value = unquote_plus(raw)
        if not re.fullmatch(r"[!-~]{1,2048}", value):
            return None
        result = value.encode("ascii")
    return result
