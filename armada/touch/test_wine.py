import os
from pathlib import Path
import socket
import struct
import subprocess
import sys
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
        self.command = ["/path/runtime/run", "--", "/path/Proton Experimental/proton", "waitforexitandrun",
                        str(self.game), "-d3d11"]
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

    def receive(self, command, **call):
        self.assertEqual(command[:-1], (*self.command[:3], "runinprefix", str(self.helper)))
        self.assertEqual(call["env"], self.env)
        self.assertEqual(call["timeout"], 3)
        self.assertNotIn("input", call)
        channel = Path(command[-1][2:].replace("\\", "/"))
        self.assertTrue(channel.is_fifo())
        self.assertEqual(channel.parent.parent, self.root)
        self.assertEqual(channel.stat().st_mode & 0o777, 0o600)
        with channel.open("rb", buffering=0) as reader:
            self.packet = reader.read(2104)
        return subprocess.CompletedProcess(command, 0)

    def test_exact_prefix_helper_receives_one_rect_and_game_path(self):
        self.serve()
        wine = self.bind()
        with patch("armada.touch.wine.subprocess.run", side_effect=self.receive) as run:
            wine.post(self.aim, 1000, 1001)
        run.assert_called_once()
        self.assertFalse(list(self.root.glob(".dsf-input-*")))
        self.assertEqual(struct.unpack_from("<QQIIdddd", self.packet),
                         (116444746000000000, 116444746010000000, 960, 540, 360, 12, 366, 14))
        self.assertEqual(self.packet[56:].decode("utf-16-le").rstrip("\0"), self.path)

    def test_delivers_ordered_keys_through_one_private_helper_session(self):
        self.serve()
        capture = self.root / "received"
        popen = subprocess.Popen
        receiver = """
from pathlib import Path
import sys

pipe, capture = map(Path, sys.argv[1:])
with pipe.open("rb") as keys, pipe.with_suffix(".ack").open("wb", buffering=0) as replies, capture.open("wb") as out:
    while packet := keys.read(2104):
        out.write(packet)
        replies.write(b"\\0")
"""

        def start(command, **call):
            self.assertEqual(command[:-1], (*self.command[:3], "runinprefix", str(self.helper)))
            self.assertEqual(call["env"], self.env)
            pipe = Path(command[-1][2:].replace("\\", "/"))
            self.assertEqual(pipe.parent.parent, self.root)
            for path in (pipe, pipe.with_suffix(".ack")):
                self.assertTrue(path.is_fifo())
                self.assertEqual(path.stat().st_mode & 0o777, 0o600)
            return popen([sys.executable, "-c", receiver, str(pipe), str(capture)], **call)

        with patch("armada.touch.wine.time", return_value=1000), \
             patch("armada.touch.wine.subprocess.Popen", side_effect=start) as run, self.bind().keyboard() as send:
            with self.assertRaises(Refused):
                send("not one key", None, 1000, 1001)
            with self.assertRaises(Refused):
                send("X", None, 997, 999)
            send("é", None, 1000, 1001)
            send(None, "backspace", 1000, 1001)
            self.set_process(51)
            with self.assertRaises(Refused):
                send("X", None, 1000, 1001)
        run.assert_called_once()
        self.assertFalse(list(self.root.glob(".dsf-input-*")))
        packets = capture.read_bytes()
        self.assertEqual(len(packets), 2 * 2104)
        for offset, kind, value in ((0, 0, 233), (2104, 1, 8)):
            packet = packets[offset:offset + 2104]
            self.assertEqual(struct.unpack_from("<QQIII", packet),
                             (116444746000000000, 116444746010000000, 0x44534B42, kind, value))
            self.assertEqual(packet[56:].decode("utf-16-le").rstrip("\0"), self.path)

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
        with patch("armada.touch.wine.subprocess.run", side_effect=subprocess.TimeoutExpired([], 3)) as run:
            with self.assertRaises(Refused):
                wine.post(self.aim, 1000, 1001)
        run.assert_called_once()
