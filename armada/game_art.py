import hashlib
import os
from pathlib import Path
import subprocess
import sys


HARVEST = Path(__file__).resolve().with_name("harvest")


def cache_root():
    default = Path.home() / ".cache"
    root = Path(os.environ.get("XDG_CACHE_HOME", str(default)))
    return (root if root.is_absolute() else default) / "ds-forever-armada/art"


def art_location(game_root):
    if override := os.environ.get("DSF_ART_DIR"):
        return Path(override).expanduser().resolve()
    digest = hashlib.sha256((game_root / ".build.info").read_bytes())
    digest.update(hashlib.sha256((HARVEST / "kit.json").read_bytes()).digest())
    return cache_root() / digest.hexdigest()[:24]


def cached_art(game_root):
    try:
        pack = art_location(game_root)
    except OSError:
        return None
    return pack if (pack / "manifest.json").is_file() else None


def prepare_art(game_root):
    pack = art_location(game_root)
    if (pack / "manifest.json").is_file():
        return pack
    if os.environ.get("DSF_ART_DIR") or not (HARVEST / "dsf-casc-read").is_file():
        return None
    pack.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    try:
        result = subprocess.run(
            [sys.executable, str(HARVEST / "harvest.py"), "--install", str(game_root),
             "--allow-missing", "--out", str(pack)],
            stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True, timeout=75, check=False,
        )
        if result.returncode:
            print("Local game art is not ready. The game can continue without it.", file=sys.stderr)
    except (OSError, subprocess.TimeoutExpired):
        print("Local game art could not be prepared. The game can continue without it.", file=sys.stderr)
    return cached_art(game_root)
