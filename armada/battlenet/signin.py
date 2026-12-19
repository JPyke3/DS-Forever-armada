"""One private launch request for ForeverGo's wow-session-bridge.exe.

Run with /usr/bin/python3 -I -B signin.py REQUEST_PATH REGION BUILD LOCALE.
Rust owns the private directory, starts Wine after READY and supervises both
processes. Only the port and a one-use random nonce go in the request file.
"""

from contextlib import contextmanager
from hashlib import sha256
import json
import os
from pathlib import Path
import secrets
import socket
import stat
import sys
from time import monotonic

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))

from bgs import Game
from wire import receive


DEVICE_FIELDS = frozenset(
    "RGKY CPGE ULNG SLNG CNME UNME UTCO CARC CREV CLVL PMEM PSZE OVER CVRA "
    "CFTC CFTD CEFC CEFD CBRD CVEN ANME ADSC MAC".split()
)


def _device(pairs):
    fields = dict(pairs)
    if (len(pairs) != len(fields) or fields.keys() != DEVICE_FIELDS
            or any(type(n) is not int or not 0 <= n < 1 << 32 for n in fields.values())):
        raise ValueError
    return fields


class Bridge:
    def __init__(self, listener, nonce):
        self.listener = listener
        self.client_proof = sha256(b"WOW-SESSION-CLIENT-1" + nonce).digest()
        self.server_proof = sha256(b"WOW-SESSION-SERVER-1" + nonce).digest()
        self.peer = None

    def _accept(self):
        deadline = monotonic() + 180
        for _ in range(16):
            remaining = deadline - monotonic()
            if remaining <= 0:
                raise TimeoutError
            self.listener.settimeout(remaining)
            peer, _ = self.listener.accept()
            try:
                proof = receive(peer, 32, min(deadline, monotonic() + 2))
                if secrets.compare_digest(proof, self.client_proof):
                    peer.sendall(self.server_proof)
                    self.listener.close()
                    return peer
            except OSError:
                pass
            peer.close()
        raise ConnectionError

    def _frame(self, limit):
        deadline = monotonic() + 30
        size = int.from_bytes(receive(self.peer, 4, deadline), "big")
        if not 1 <= size <= limit:
            raise ValueError
        return receive(self.peer, size, deadline)

    def device(self):
        self.peer = self._accept()
        data = self._frame(4096)
        if not isinstance(json.loads(data.decode("utf-8"), object_pairs_hook=_device), dict):
            raise ValueError
        return data

    def launch(self, token):
        if not 1 <= len(token) <= 2048 or any(b < 32 or b > 126 for b in token):
            raise ValueError
        self.peer.settimeout(30)
        self.peer.sendall(len(token).to_bytes(4, "big") + token)
        if self._frame(128) != b"STARTED":
            raise ValueError
        return 0


@contextmanager
def listen(path):
    parent = path.parent.lstat()
    if not stat.S_ISDIR(parent.st_mode) or parent.st_uid != os.getuid() or parent.st_mode & 0o077:
        raise PermissionError
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen(4)
        nonce = secrets.token_bytes(32)
        bridge = Bridge(listener, nonce)
        fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
        try:
            with os.fdopen(fd, "w", encoding="ascii") as request:
                request.write(f"{listener.getsockname()[1]}\n{nonce.hex()}\n")
            del nonce
            yield bridge
        finally:
            if bridge.peer is not None:
                bridge.peer.close()
            path.unlink(missing_ok=True)


def main():
    # WebKit and native libraries share our file descriptors. Reserve the
    # launcher pipe for READY, and discard diagnostics that could contain URLs.
    ready = os.dup(1)
    with open(os.devnull, "wb") as sink:
        os.dup2(sink.fileno(), 1)
        os.dup2(sink.fileno(), 2)
    for name in ("SSLKEYLOGFILE", "WEBKIT_INSPECTOR_SERVER", "WEBKIT_INSPECTOR_HTTP_SERVER"):
        os.environ.pop(name, None)

    deadline = monotonic() + 600
    _, request, region, build, locale = sys.argv
    game = Game(region, int(build), locale)
    try:
        from browser import Dialog
        dialog = Dialog()
    except (ImportError, ValueError, RuntimeError):
        return 3
    with listen(Path(request)) as bridge:
        os.write(ready, b"READY\n")
        os.close(ready)
        return dialog.run(game, bridge, deadline)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except KeyboardInterrupt:
        sys.exit(2)
    except Exception:
        sys.exit(7)
