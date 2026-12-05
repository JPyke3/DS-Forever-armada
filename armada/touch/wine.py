import os
from pathlib import Path
import stat
import struct
import subprocess
from tempfile import TemporaryDirectory

from .controls import POST_SECONDS, Refused


_WINDOWS_EPOCH = 116444736000000000
_PATH_CHARS = 1024
_PROC_ROOT = Path("/proc")
_KEYBOARD_TAG = 0x44534B42
_KEY_ACTIONS = {"backspace": 8, "tab": 9, "enter": 13}


def _filetime(unix_seconds):
    return _WINDOWS_EPOCH + int(unix_seconds * 10_000_000)


def _process_start(proc):
    return (proc / "stat").read_bytes().rpartition(b") ")[2].split()[19]


def _submit_packet(command, env, directory, request):
    with TemporaryDirectory(dir=directory, prefix=".dsf-input-") as tmp:
        pipe = Path(tmp) / "input"
        os.mkfifo(pipe, mode=0o600)
        channel = os.open(pipe, os.O_RDWR | os.O_NONBLOCK)
        try:
            if os.write(channel, request) != len(request):
                raise OSError("Incomplete WoW input packet")
            path = "Z:" + str(pipe).replace("/", "\\")
            result = subprocess.run((*command, path), env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                    stderr=subprocess.DEVNULL, timeout=POST_SECONDS, check=False)
            return result.returncode
        finally:
            os.close(channel)


class WinePost:
    """Run the packaged helper in the ARM64 Proton prefix already running the selected game."""

    def __init__(self, launch, env, game_pid, helper):
        try:
            if os.getuid() == 0 or os.geteuid() != os.getuid():
                raise ValueError
            index = launch.index("waitforexitandrun")
            if (index < 1 or tuple(launch[index + 2:]) not in ((), ("-d3d11",))
                    or type(game_pid) is not int or game_pid <= 1):
                raise ValueError
            game = Path(launch[index + 1]).resolve(strict=True)
            prefix = (Path(env["STEAM_COMPAT_DATA_PATH"]) / "pfx").resolve(strict=True)
            if (game.parent.name != "_forever_" or game.name.casefold() != "wow-arm64.exe"
                    or not game.is_file() or (prefix / "dosdevices/z:").resolve(strict=True) != Path("/")):
                raise ValueError
            helper = Path(helper).resolve(strict=True)
            if not helper.is_file():
                raise ValueError
            self._proc = _PROC_ROOT / str(game_pid)
            if self._proc.stat().st_uid != os.getuid():
                raise ValueError
            self._start = _process_start(self._proc)
            proc_env = dict(entry.split(b"=", 1) for entry in (self._proc / "environ").read_bytes().split(b"\0") if b"=" in entry)
            if Path(os.fsdecode(proc_env[b"WINEPREFIX"])).resolve(strict=True) != prefix:
                raise ValueError
            path = (self._proc / "cmdline").read_bytes().split(b"\0", 1)[0].decode("utf-8")
            if (not path.startswith("Z:\\") or Path(path[2:].replace("\\", "/")).resolve(strict=True) != game
                    or _process_start(self._proc) != self._start):
                raise ValueError
            self._path = path.encode("utf-16-le")
            if len(self._path) >= _PATH_CHARS * 2:
                raise ValueError
            self._prefix = prefix
            self._command = (*launch[:index], "runinprefix", str(helper))
            self._env = dict(env)
        except (OSError, ValueError, KeyError, IndexError) as exc:
            raise Refused("Cannot bind to the running WoW Forever Proton session") from exc

    def _running(self):
        if _process_start(self._proc) != self._start:
            return False
        info = self._prefix.stat()
        directory = f"server-{info.st_dev:x}-{info.st_ino:x}"
        # Wine can place its server socket below XDG_RUNTIME_DIR or /tmp.
        roots = [Path("/tmp") / f".wine-{os.getuid()}"]
        if self._env.get("XDG_RUNTIME_DIR"):
            roots.append(Path(self._env["XDG_RUNTIME_DIR"]) / "wine")
        for root in roots:
            try:
                sock = (root / directory / "socket").stat()
            except FileNotFoundError:
                continue
            if stat.S_ISSOCK(sock.st_mode) and sock.st_uid == os.getuid():
                return True
        return False

    def key(self, text, action, published_at, expires_at):
        if action in _KEY_ACTIONS and text is None:
            kind, value = 1, _KEY_ACTIONS[action]
        elif action is None and isinstance(text, str) and len(text) == 1 and text.isprintable():
            kind, value = 0, ord(text)
        else:
            raise Refused("Unsupported keyboard key")
        packet = struct.pack("<QQIII28x", _filetime(published_at), _filetime(expires_at), _KEYBOARD_TAG, kind, value)
        packet += self._path.ljust(_PATH_CHARS * 2, b"\0")
        try:
            if not self._running():
                raise Refused("WoW's Proton session has closed")
            result = _submit_packet(self._command, self._env, self._prefix.parent, packet)
        except (OSError, IndexError, subprocess.TimeoutExpired):
            raise Refused("The game keyboard could not reach WoW") from None
        if result != 0:
            raise Refused("WoW’s keyboard target was not available")

    def post(self, aim, published_at, expires_at):
        try:
            if not self._running():
                raise Refused("WoW's Proton session has closed")
            request = struct.pack("<QQIIdddd", _filetime(published_at), _filetime(expires_at),
                                  aim.width, aim.height, aim.left, aim.top, aim.right, aim.bottom)
            request += self._path.ljust(_PATH_CHARS * 2, b"\0")
            result = _submit_packet(self._command, self._env, self._prefix.parent, request)
        except (OSError, IndexError) as exc:
            raise Refused("WoW's Proton session is unavailable") from exc
        except subprocess.TimeoutExpired as exc:
            raise Refused("WoW click result timed out; not retried") from exc
        if result != 0:
            raise Refused({2: "WoW click expired or request was invalid", 3: "No unique WoW client window",
                           4: "WoW client does not match the TapPad geometry", 5: "WoW click could not be posted",
                           6: "WoW changed after the press; release was not confirmed"}.get(
                               result, "Proton could not run the WoW click helper"))
