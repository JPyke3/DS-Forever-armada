import os
from pathlib import Path
import socket
import struct
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from armada.touch import WinePost, Refused
from armada.touch.controls import Aim


@unittest.skipIf(os.getuid() == 0, "the transport refuses elevated execution")
class WineTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(TemporaryDirectory())).resolve()
        self.game = self.root / "_forever_" / "Wow-ARM64.exe"
        self.game.parent.mkdir()
        self.game.touch()
        self.helper = self.root / "post.exe"
        self.helper.touch()
        self.prefix = self.root / "pfx"
        drives = self.prefix / "dosdevices"
        drives.mkdir(parents=True)
        (drives / "z:").symlink_to("/")
        self.proc = self.root / "proc" / "42"
        self.proc.mkdir(parents=True)
        self.enterContext(patch("armada.touch.wine._PROC_ROOT", self.proc.parent))
        self.path = "Z:" + str(self.game).replace("/", "\\")
        (self.proc / "cmdline").write_bytes(self.path.encode() + b"\x00")
        (self.proc / "environ").write_bytes(os.fsencode(f"WINEPREFIX={self.prefix}") + b"\x00")
        self.set_process(50)
        self.env = {"STEAM_COMPAT_DATA_PATH": str(self.root), "XDG_RUNTIME_DIR": str(self.root)}
        self.command = ["/path/runtime/run", "--", "/path/Proton Experimental/proton", "waitforexitandrun", str(self.game)]
        pfx = self.prefix.stat()
        self.sock = self.root / "wine" / f"server-{pfx.st_dev:x}-{pfx.st_ino:x}" / "socket"
        self.sock.parent.mkdir(parents=True)
        self.aim = Aim(960, 540, 360, 12, 366, 14)

    def set_process(self, started):
        (self.proc / "stat").write_text("42 (Wow-ARM64.exe) R " + "0 " * 18 + f"{started} 0\n")

    def bind(self):
        return WinePost(self.command, self.env, 42, self.helper)

    def serve(self):
        sock = self.enterContext(socket.socket(socket.AF_UNIX))
        sock.bind(str(self.sock))
        sock.listen()

    def test_exact_prefix_helper_receives_one_rect_and_game_path(self):
        self.serve()
        wine = self.bind()
        with patch("armada.touch.wine.subprocess.run", return_value=subprocess.CompletedProcess([], 0)) as run:
            wine.post(self.aim, 1000, 1001)
        run.assert_called_once()
        args, call = run.call_args
        self.assertEqual(args[0], (*self.command[:-2], "runinprefix", str(self.helper)))
        self.assertEqual(call["env"], self.env)
        self.assertEqual(struct.unpack_from("<QQIIdddd", call["input"]),
                         (116444746000000000, 116444746010000000, 960, 540, 360, 12, 366, 14))
        self.assertEqual(call["input"][56:].decode("utf-16-le").rstrip("\0"), self.path)
        self.assertEqual(call["timeout"], 1.5)

    def test_no_runner_on_wrong_prefix_missing_server_or_reused_pid(self):
        wine = self.bind()
        with patch("armada.touch.wine.subprocess.run") as run:
            with self.assertRaises(Refused):
                wine.post(self.aim, 1000, 1001)
            self.serve()
            self.set_process(51)
            with self.assertRaises(Refused):
                wine.post(self.aim, 1000, 1001)
            (self.proc / "environ").write_bytes(b"WINEPREFIX=/tmp\x00")
            with self.assertRaises(Refused):
                self.bind()
        run.assert_not_called()

    def test_timeout_is_not_retried(self):
        self.serve()
        wine = self.bind()
        with patch("armada.touch.wine.subprocess.run", side_effect=subprocess.TimeoutExpired([], 1.5)) as run:
            with self.assertRaises(Refused):
                wine.post(self.aim, 1000, 1001)
        run.assert_called_once()
