from hashlib import sha256
import json
from pathlib import Path
import socket
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

from signin import listen


DEVICE = json.dumps(dict.fromkeys(
    "RGKY CPGE ULNG SLNG CNME UNME UTCO CARC CREV CLVL PMEM PSZE OVER CVRA "
    "CFTC CFTD CEFC CEFD CBRD CVEN ANME ADSC MAC".split(), 123
)).encode()


def frame(data):
    return len(data).to_bytes(4, "big") + data


class BridgeTests(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.request = Path(directory.name) / "request"

    def test_cli_fails_quietly_without_a_display(self):
        args = ["/usr/bin/python3", "-I", "-B", ROOT / "signin.py", self.request]
        for region, code in (("us", 3), ("bad", 7)):
            result = subprocess.run([*args, region, "12345", "enUS"], env={"HOME": str(self.request.parent)},
                                    capture_output=True, timeout=10)
            self.assertEqual((result.returncode, result.stdout, result.stderr), (code, b"", b""))
            self.assertFalse(self.request.exists())

    def test_private_one_use_request(self):
        with listen(self.request):
            port, nonce = self.request.read_text().splitlines()
            self.assertTrue(0 < int(port) < 65536)
            self.assertEqual(len(bytes.fromhex(nonce)), 32)
            self.assertEqual(self.request.stat().st_mode & 0o777, 0o600)
        self.assertFalse(self.request.exists())
        with listen(self.request):
            self.assertNotEqual(nonce, self.request.read_text().splitlines()[1])
        self.request.symlink_to(self.request.parent / "other")
        with self.assertRaises(FileExistsError), listen(self.request):
            self.fail("followed a symlink")
        self.assertTrue(self.request.is_symlink())
        self.request.unlink()
        self.request.parent.chmod(0o755)
        with self.assertRaises(PermissionError), listen(self.request):
            self.fail("created a public request")

    def test_mutual_proof_and_launch(self):
        with listen(self.request) as bridge:
            port, nonce = self.request.read_text().splitlines()
            self.request.unlink()
            address = ("127.0.0.1", int(port))
            nonce = bytes.fromhex(nonce)
            server = sha256(b"WOW-SESSION-SERVER-1" + nonce).digest()
            with socket.create_connection(address, 2) as bogus, socket.create_connection(address, 2) as wine:
                bogus.sendall(server)
                wine.sendall(sha256(b"WOW-SESSION-CLIENT-1" + nonce).digest() + frame(DEVICE))
                self.assertEqual(bridge.device(), DEVICE)
                self.assertEqual(bogus.recv(32), b"")
                self.assertEqual(wine.recv(32, socket.MSG_WAITALL), server)
                self.assertFalse(self.request.exists())
                with self.assertRaises(ValueError):
                    bridge.launch(b"bad\ntoken")
                wine.sendall(frame(b"STARTED"))
                self.assertEqual(bridge.launch(b"game"), 0)
                self.assertEqual(wine.recv(8, socket.MSG_WAITALL), frame(b"game"))

    def test_invalid_device_or_launch_status(self):
        for data in (frame(b"{}"), frame(DEVICE.replace(b"123", b"true", 1)),
                     frame(DEVICE.replace(b"123", b"-1", 1)), frame(DEVICE[:-1] + b',"MAC":1}'),
                     (4097).to_bytes(4, "big"), frame(DEVICE)):
            with listen(self.request) as bridge:
                port, nonce = self.request.read_text().splitlines()
                with socket.create_connection(("127.0.0.1", int(port)), 2) as wine:
                    wine.sendall(sha256(b"WOW-SESSION-CLIENT-1" + bytes.fromhex(nonce)).digest() + data)
                    if data == frame(DEVICE):
                        bridge.device()
                        wine.sendall(frame(b"ERROR:12"))
                        with self.assertRaises(ValueError):
                            bridge.launch(b"game")
                    else:
                        with self.assertRaises(ValueError):
                            bridge.device()
