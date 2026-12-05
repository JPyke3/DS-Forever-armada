from contextlib import contextmanager
from hashlib import md5
from pathlib import Path
import re
import subprocess


class TerrainError(RuntimeError):
    """Terrain input could not be opened, parsed, or read reliably."""


class MissingAsset(TerrainError):
    pass


@contextmanager
def open_reader(helper, install, locale, cache):
    command = [str(Path(helper).resolve()), str(install), str(locale), str(cache or "")]
    try:
        proc = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    except OSError as exc:
        raise TerrainError(f"cannot start dsf-casc-read: {exc}") from exc

    def header():
        line = proc.stdout.readline(8192)
        if not line.endswith(b"\n"):
            raise TerrainError("incomplete response from dsf-casc-read")
        return line

    def read(fid):
        try:
            proc.stdin.write(f"{fid}\n".encode("ascii"))
            proc.stdin.flush()
        except OSError as exc:
            raise TerrainError(f"cannot send file data ID {fid} to dsf-casc-read") from exc
        line = header()
        if line.startswith(b"error "):
            raise MissingAsset(f"file data ID {fid}: {line[6:-1].decode(errors='replace')}")
        match = re.fullmatch(rb"ok ([0-9]{1,9}) ([a-f0-9]{32})\n", line)
        if not match or not 0 < int(match[1]) <= 256 << 20:
            raise TerrainError(f"invalid dsf-casc-read response for file data ID {fid}")
        size = int(match[1])
        data = proc.stdout.read(size)
        if len(data) != size or md5(data, usedforsecurity=False).hexdigest().encode("ascii") != match[2]:
            raise TerrainError(f"short read or content key mismatch for file data ID {fid}")
        return data

    try:
        status = header()
        if status != b"ready\n":
            raise TerrainError(status.decode(errors="replace").strip().removeprefix("error "))
        yield read
    finally:
        try:
            proc.stdin.close()
        except BrokenPipeError:
            pass
        proc.stdout.close()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
