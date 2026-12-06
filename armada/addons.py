"""Install the bundled DS Forever addons before launching WoW."""

from __future__ import annotations

import hashlib
import os
from pathlib import Path
import re
import stat
from tempfile import NamedTemporaryFile

_ADDONS = Path("Interface/AddOns")
_CONFIG = Path("WTF/Config.wtf")
_DISABLED_ADDON = re.compile(
    rb"^((?:\xef\xbb\xbf)?[ \t]*([A-Za-z0-9_]+)[ \t]*:[ \t]*)disabled(?=[ \t]*\r?$)",
    re.MULTILINE,
)


def _addon_files(assets: Path) -> dict[Path, bytes]:
    manifest = assets / "manifest.txt"
    lines = manifest.read_text(encoding="ascii").splitlines()
    if not lines or not re.fullmatch(r"set [0-9]+", lines[0]):
        raise ValueError(f"Missing set header in {manifest}")

    files = {}
    for line in filter(None, lines[1:]):
        entry = re.fullmatch(r"([0-9a-fA-F]{32})  (.+)", line)
        if entry is None:
            raise ValueError(f"Invalid entry in {manifest}: {line!r}")
        digest, name = entry.groups()
        parts = name.split("/")
        if (len(parts) < 2 or any(part in ("", ".", "..") for part in parts)
                or any(char in name for char in "\\:\x00")):
            raise ValueError(f"Invalid addon path in {manifest}: {name!r}")
        relative = Path(*parts)
        if relative in files:
            raise ValueError(f"Duplicate addon path in {manifest}: {name!r}")
        data = (assets / "addons" / relative).read_bytes()
        if hashlib.md5(data, usedforsecurity=False).hexdigest() != digest.lower():
            raise ValueError(f"Bundled addon checksum mismatch: {name}")
        files[relative] = data

    if not files:
        raise ValueError(f"No addon files listed in {manifest}")
    return files


def _read_existing(root: Path, relative: Path) -> tuple[bytes | None, int | None]:
    path = root
    try:
        for part in relative.parts[:-1]:
            path /= part
            if not stat.S_ISDIR(path.lstat().st_mode):
                raise OSError(f"Not a real directory: {path}")
        path /= relative.name
        mode = path.lstat().st_mode
        if not stat.S_ISREG(mode):
            raise OSError(f"Not a regular file: {path}")
        return path.read_bytes(), stat.S_IMODE(mode)
    except FileNotFoundError:
        return None, None


def _enable_cvar(config: bytes, key: bytes) -> bytes:
    updated, count = re.subn(
        rb'^(?P<prefix>(?:\xef\xbb\xbf)?[ \t]*SET[ \t]+' + re.escape(key) + rb'[ \t]+")'
        rb'[^"\r\n]*(?=")',
        rb"\g<prefix>1", config, flags=re.IGNORECASE | re.MULTILINE,
    )
    if count:
        return updated

    newline = b"\r\n" if b"\r\n" in config else b"\n"
    if config not in (b"", b"\xef\xbb\xbf") and not config.endswith(b"\n"):
        config += newline
    return config + b'SET ' + key + b' "1"' + newline


def _replace(path: Path, data: bytes, mode: int | None) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with NamedTemporaryFile(dir=path.parent, prefix=".dsf-", delete=False) as file:
        temporary = Path(file.name)
        try:
            file.write(data)
            if mode is not None:
                os.fchmod(file.fileno(), mode)
            file.close()
            temporary.replace(path)
        finally:
            temporary.unlink(missing_ok=True)


def _addon_lists(flavor: Path):
    accounts = flavor / "WTF/Account"

    def directories(parent):
        try:
            with os.scandir(parent) as entries:
                for entry in entries:
                    if entry.name.casefold() != "savedvariables" and entry.is_dir(follow_symlinks=False):
                        yield Path(entry.path)
        except FileNotFoundError:
            return

    try:
        if not stat.S_ISDIR(accounts.lstat().st_mode):
            return
    except FileNotFoundError:
        return

    for account in directories(accounts):
        yield account / "AddOns.txt"
        for realm in directories(account):
            for character in directories(realm):
                yield character / "AddOns.txt"


def prepare(flavor: Path, assets: Path, *, product: str | None = None, region: str = "us") -> None:
    """Install manifest-listed files and configure the client with the game stopped."""
    changes = []
    files = _addon_files(assets)
    for relative, wanted in files.items():
        relative = _ADDONS / relative
        current, mode = _read_existing(flavor, relative)
        if current != wanted:
            changes.append((relative, wanted, mode))

    current, mode = _read_existing(flavor, _CONFIG)
    enabled = _enable_cvar(current or b"", b"developerLog")
    if product:
        for key in (b"GamePadEnable", b"InputDeviceInterfaceStyle"):
            enabled = _enable_cvar(enabled, key)
        flavor_info = Path(".flavor.info")
        existing, _ = _read_existing(flavor, flavor_info)
        if existing is None:
            changes.append((flavor_info, f"Product Flavor!STRING:0\n{product}\n".encode(), None))
        portal = "test" if product == "wow_classic_beta" else "kr" if region == "tw" else region
        defaults = {"textLocale": "enUS", "audioLocale": "enUS", "portal": portal, "agentUID": product,
                    "gxApi": "D3D11", "graphicsQuality": "0", "gxMaximize": "1",
                    "gxWindowedResolution": "1920x1080", "GamepadDisableTooltips": "1",
                    "GamePadTurnWithCamera": "1"}
        keys = {match.lower() for match in re.findall(rb"^(?:\xef\xbb\xbf)?[ \t]*SET[ \t]+([a-zA-Z0-9_]+)[ \t]+", enabled, re.I | re.M)}
        # WoW's automatic scale at Android's default 720p is 1.0. Keep either saved scale key.
        if keys.isdisjoint((b"useuiscale", b"uiscale")):
            defaults.update(useUiScale="1", uiScale="1")
        newline = b"\r\n" if b"\r\n" in enabled else b"\n"
        for key, value in defaults.items():
            if key.lower().encode() not in keys:
                if not enabled.endswith(b"\n"):
                    enabled += newline
                enabled += f'SET {key} "{value}"'.encode() + newline
    if current != enabled:
        changes.append((_CONFIG, enabled, mode))

    managed = {path.parts[0].encode("ascii") for path in files if path.suffix == ".toc"}
    if managed:
        for path in _addon_lists(flavor):
            if path.is_symlink():
                continue
            relative = path.relative_to(flavor)
            current, mode = _read_existing(flavor, relative)
            if current is None:
                continue
            enabled = _DISABLED_ADDON.sub(
                lambda line: line[1] + b"enabled" if line[2] in managed else line[0], current,
            )
            if enabled != current:
                changes.append((relative, enabled, mode))

    for relative, data, mode in changes:
        _replace(flavor / relative, data, mode)
