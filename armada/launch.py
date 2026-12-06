import json
import os
import re
import shutil
import subprocess
from collections.abc import Mapping
from dataclasses import dataclass
from pathlib import Path
from time import monotonic, sleep


FLAVORS = {"_forever_": ("wowf", "Wow-arm64.exe"), "_classic_beta_": ("wow_classic_beta", "WowB-ARM64.exe")}


@dataclass(frozen=True)
class Game:
    root: Path
    product: str
    executable: Path

    @property
    def flavor(self) -> Path:
        return self.executable.parent


def game_at(root: Path) -> Game | None:
    root = root.resolve()
    info = root / ".build.info"
    if not info.is_file() or not (root / "Data").is_dir():
        return None
    lines = info.read_text(encoding="utf-8-sig").splitlines()
    if not lines:
        return None
    columns = [column.split("!", 1)[0] for column in lines[0].split("|")]
    if "Product" not in columns:
        return None
    index = columns.index("Product")
    products = {row[index] for line in lines[1:] if len(row := line.split("|")) > index}
    for flavor, (product, filename) in FLAVORS.items():
        directory = root / flavor
        if product not in products or not directory.is_dir():
            continue
        for path in directory.iterdir():
            if path.name.casefold() == filename.casefold() and path.is_file():
                return Game(root, product, path)
    return None


@dataclass(frozen=True)
class Runtime:
    steam: Path
    proton: Path
    container: Path | None = None


def runtime_at(home: Path, system_tools: Path = Path("/usr/share/steam/compatibilitytools.d")) -> Runtime:
    steam = home / ".local/share/Steam"
    if not steam.is_dir():
        steam = home / ".steam/steam"
    if not steam.is_dir():
        raise RuntimeError("Open Steam on Armada once so it can set up its runtime.")
    common = steam / "steamapps/common"
    runner = common / "SteamLinuxRuntime_4-arm64/run"
    container = runner if runner.is_file() and os.access(runner, os.X_OK) else None
    override = os.environ.get("DSF_PROTON")
    if override:
        tools = [Path(override).expanduser().resolve()]
    else:
        tools = []
        if container:
            tools.extend([
                steam / "compatibilitytools.d/proton-11.0-2e-arm64-fix",
                common / "Proton Experimental (ARM64)",
                common / "Proton 11.0 (ARM64)",
            ])
        tools.extend(sorted(system_tools.glob("*-arm64*"), reverse=True))
    for tool in tools:
        proton = tool / "proton"
        if proton.is_file() and os.access(proton, os.X_OK):
            return Runtime(steam, proton, container)
    raise RuntimeError("No ARM64 Proton found. Install Armada’s ARM64 Proton through Steam.")


def launched_by_steam(env: Mapping[str, str]) -> bool:
    return re.fullmatch(r"[1-9][0-9]*", env.get("SteamGameId", "")) is not None


def launch_spec(runtime: Runtime, game: Game, prefix: Path) -> tuple[list[str], dict[str, str]]:
    prefix.mkdir(mode=0o700, parents=True, exist_ok=True)
    env = os.environ.copy()
    if env.pop("DSF_GTK_TU_DEBUG", None) == "flushall" and env.get("TU_DEBUG") == "flushall":
        del env["TU_DEBUG"]
    env.update(
        STEAM_COMPAT_CLIENT_INSTALL_PATH=str(runtime.steam),
        STEAM_COMPAT_DATA_PATH=str(prefix),
        STEAM_COMPAT_INSTALL_PATH=str(game.root),
    )
    if not launched_by_steam(env):
        env.update(SteamAppId="0", SteamGameId="0")
    command = [str(runtime.proton), "waitforexitandrun", str(game.executable), "-d3d11"]
    if runtime.container:
        env["STEAM_COMPAT_TOOL_PATHS"] = os.pathsep.join(map(str, (runtime.proton.parent, runtime.container.parent)))
        command = [str(runtime.container), "--", *command]
    return command, env


def wait_for_game_window(process, game: Game, prefix: Path) -> bool:
    """Wait until the compositor manages this Proton session's WoW window."""
    xprop = shutil.which("xprop")
    if not xprop or not os.environ.get("DISPLAY"):
        return process.poll() is None

    def property_value(*args):
        try:
            return subprocess.run([xprop, "-notype", *args], stdout=subprocess.PIPE,
                                  stderr=subprocess.DEVNULL, timeout=1, check=True).stdout
        except (OSError, subprocess.SubprocessError):
            return None

    prefix_entry = b"STEAM_COMPAT_DATA_PATH=" + os.fsencode(prefix)
    until = monotonic() + 55
    while process.poll() is None and monotonic() < until:
        clients = property_value("-root", "_NET_CLIENT_LIST")
        if clients is None:
            break
        for window in re.findall(rb"0x[0-9a-f]+", clients):
            value = property_value("-id", window.decode("ascii"), "_NET_WM_PID") or b""
            if match := re.fullmatch(rb"_NET_WM_PID = ([1-9][0-9]*)\s*", value):
                proc = Path("/proc") / match[1].decode("ascii")
                try:
                    if (proc / "comm").read_text(errors="replace").strip().casefold() != game.executable.name.casefold():
                        continue
                    if prefix_entry in (proc / "environ").read_bytes().split(b"\0"):
                        return True
                except OSError:
                    continue
        sleep(.35)
    return process.poll() is None


@dataclass(frozen=True)
class Settings:
    root: Path
    region: str
    polestar: bool = False
    smart_graphics: bool = False

    @classmethod
    def read(cls, path: Path) -> "Settings | None":
        try:
            doc = json.loads(path.read_text(encoding="utf-8"))
            return cls(Path(doc["game_root"]), doc["region"],
                       doc.get("polestar") is True, doc.get("smart_graphics") is True)
        except (FileNotFoundError, ValueError, TypeError, KeyError):
            return None

    def write(self, path: Path) -> None:
        temporary = path.with_suffix(".tmp")
        temporary.write_text(json.dumps({"game_root": str(self.root), "region": self.region,
                                         "polestar": self.polestar, "smart_graphics": self.smart_graphics}) + "\n",
                             encoding="utf-8")
        temporary.replace(path)
