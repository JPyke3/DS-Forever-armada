import hashlib
import os
from pathlib import Path
import signal
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import monotonic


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


def prepare_art(game_root, cancelled):
    pack = art_location(game_root)
    if (pack / "manifest.json").is_file():
        return pack
    if os.environ.get("DSF_ART_DIR") or not (HARVEST / "dsf-casc-read").is_file():
        return None
    pack.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    try:
        with TemporaryDirectory(prefix=".dsf-art-", dir=pack.parent) as directory:
            staged = Path(directory) / "pack"
            command = [sys.executable, str(HARVEST / "harvest.py"), "--install", str(game_root),
                       "--allow-missing", "--out", str(staged)]
            with subprocess.Popen(command, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                  start_new_session=True) as process:
                deadline = monotonic() + 75.
                try:
                    while True:
                        if cancelled():
                            raise InterruptedError("Setup cancelled.")
                        remaining = deadline - monotonic()
                        if remaining <= 0:
                            raise subprocess.TimeoutExpired(command, 75)
                        try:
                            status = process.wait(timeout=min(.1, remaining))
                            break
                        except subprocess.TimeoutExpired:
                            continue
                finally:
                    if process.poll() is None:
                        try:
                            os.killpg(process.pid, signal.SIGKILL)
                        except ProcessLookupError:
                            pass
            if cancelled():
                raise InterruptedError("Setup cancelled.")
            if status:
                print("Local game art is not ready. The game can continue without it.", file=sys.stderr)
            else:
                staged.rename(pack)
    except InterruptedError:
        raise
    except (OSError, subprocess.TimeoutExpired):
        print("Local game art could not be prepared. The game can continue without it.", file=sys.stderr)
    return cached_art(game_root)
