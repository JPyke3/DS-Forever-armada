from dataclasses import dataclass
from hashlib import sha256
from pathlib import Path
import re
import shutil
import stat
from tempfile import TemporaryDirectory
from urllib.request import build_opener, Request
from zipfile import BadZipFile, ZipFile

if __package__:
    from .client_install import InstallError, _HttpsOnly
else:
    from client_install import InstallError, _HttpsOnly


@dataclass(frozen=True)
class Addon:
    folders: tuple[str, ...]
    url: str
    size: int
    digest: str


QUESTIEDB = Addon(("QuestieDB",),
    "https://github.com/Questie/QuestieDB/releases/download/v1.1.10/QuestieDB-1.1.10-Forever.zip",
    8_328_821, "b10b30cc5f93c74abaffc14cb1c2cd16f1201fc9232b02cb2d8421b9507e1ff4")
POLESTAR = Addon(("Polestar", "Polestar_Nav"),
    "https://github.com/fitzforge/polestar/releases/download/v0.4.4.2/Polestar-0.4.4.2.zip",
    96_185_201, "def673c031fddb5f36ef5943f252b413b8376e4a2375759114ad10c421aab9ec")
SMART_GRAPHICS = Addon(("ForeverSmartGraphics",),
    "https://github.com/racha/forever-smart-graphics/releases/download/v1.1.0/ForeverSmartGraphics-v1.1.0.zip",
    220_654, "c92a8a374c94d78d7aec61e018351fe27a5bfc626b2bb37bbd55984c1a8d7d7e")
LIMIT = 512 << 20


def download(addon, destination):
    total = 0
    digest = sha256()
    opener = build_opener(_HttpsOnly())
    with opener.open(Request(addon.url), timeout=12) as response, destination.open("xb") as out:
        while data := response.read(1 << 18):
            total += len(data)
            if total > addon.size:
                raise ValueError("Add-on download exceeds expected size")
            digest.update(data)
            out.write(data)
    if total != addon.size or digest.hexdigest() != addon.digest:
        raise ValueError("Add-on download checksum mismatch")


def unpack(addon, archive, stage):
    seen = set()
    with ZipFile(archive) as zipped:
        entries = zipped.infolist()
        if len(entries) > 16000 or sum(entry.file_size for entry in entries) > LIMIT:
            raise ValueError("Add-on archive is too large")
        for entry in entries:
            name = entry.filename.rstrip("/")
            parts = name.split("/")
            kind = stat.S_IFMT(entry.external_attr >> 16)
            if (any(part in ("", ".", "..") for part in parts) or re.search(r"[\\:\x00-\x1f]", name)
                    or kind not in (0, stat.S_IFDIR, stat.S_IFREG)):
                raise ValueError("Invalid path or file type in add-on archive")
            if entry.is_dir() or parts[0] not in addon.folders:
                continue
            if len(parts) < 2 or name.casefold() in seen:
                raise ValueError("Duplicate add-on path")
            seen.add(name.casefold())
            target = stage.joinpath(*parts)
            target.parent.mkdir(parents=True, exist_ok=True)
            with zipped.open(entry) as source, target.open("xb") as out:
                shutil.copyfileobj(source, out)
    for folder in addon.folders:
        if not any((stage / folder).glob("*.toc")):
            raise ValueError(f"Missing {folder} add-on manifest")
    if addon.folders == QUESTIEDB.folders:
        text = (stage / "QuestieDB/src/config.lua").read_text(encoding="utf-8")
        lower = re.search(r"\bminSupportedContract\s*=\s*(\d+)", text)
        upper = re.search(r"\bcontractVersion\s*=\s*(\d+)", text)
        if not lower or not upper or not int(lower[1]) <= 1 <= int(upper[1]):
            raise ValueError("QuestieDB does not advertise contract 1")


def install_dependencies(flavor, polestar, progress, *, smart_graphics=False):
    addons = flavor / "Interface/AddOns"
    if any(part.is_symlink() for part in (addons.parent, addons)) or not addons.is_dir():
        return
    requested = [QUESTIEDB]
    if polestar:
        requested.append(POLESTAR)
    if smart_graphics:
        requested.append(SMART_GRAPHICS)
    errors = []
    for addon in requested:
        if any((addons / folder).exists() or (addons / folder).is_symlink() for folder in addon.folders):
            continue
        progress(f"Downloading {addon.folders[0]}…")
        try:
            with TemporaryDirectory(prefix=".dsf-dependency-", dir=addons) as work:
                stage = Path(work)
                archive = stage / "download.zip"
                download(addon, archive)
                unpack(addon, archive, stage)
                if any((addons / folder).exists() or (addons / folder).is_symlink() for folder in addon.folders):
                    continue
                for folder in addon.folders:
                    (stage / folder).rename(addons / folder)
        except InterruptedError:
            raise
        except (OSError, BadZipFile, InstallError, ValueError) as exc:
            errors.append(exc)
    if errors:
        raise errors[0]
