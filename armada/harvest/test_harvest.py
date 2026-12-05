"""CLI tests. All payloads are synthetic and stay in temporary directories."""

import hashlib
import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest

from PIL import Image

HERE = Path(__file__).resolve().parent


def wdc(records, names=None):
    n = len(records)
    width = len(records[0])
    stride = width * 4
    strings = b""
    if names:
        for i, name in enumerate(names):
            records[i][0] = (n - i) * stride + len(strings)
            strings += name.encode() + b"\0"
    data = bytearray(204)
    data[:4] = b"WDC5"
    struct.pack_into("<III", data, 136, n, width, stride)
    struct.pack_into("<7I", data, 176, width, 0, 0, width * 24, 0, 0, 1)
    offset = 244 + width * (4 + 24)
    data += struct.pack("<Q8I", 0, offset, n, len(strings), 0, n * 4, 0, 0, 0)
    data += bytes(4 * width)
    for i in range(width):
        data += struct.pack("<HH5I", i * 32, 32, 0, 0, 0, 0, 0)
    data += b"".join(struct.pack("<" + "I" * width, *row) for row in records)
    data += strings + struct.pack("<" + "I" * n, *range(1, n + 1))
    return data


def blp(payload, *, size, encoding, alpha=0, mode=0, palette=b""):
    header = bytearray(148)
    struct.pack_into("<4sIBBBBIII", header, 0, b"BLP2", 1, encoding, alpha, mode, 1, *size, 148 + len(palette))
    struct.pack_into("<I", header, 84, len(payload))
    return header + palette + payload


class Harvest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.decoded = self.root / "decoded"
        self.decoded.mkdir()
        self.out = self.root / "pack"
        for fid in (615958, 615960, 615962):
            self.put(fid, b"\0\1\0\0" + str(fid).encode())

    def put(self, fid, data):
        (self.decoded / str(fid)).write_bytes(data)

    def cli(self, *args, source=None):
        return subprocess.run([sys.executable, str(HERE / "harvest.py"), "--out", str(self.out),
                               *(source or ("--decoded", str(self.decoded))), *args], capture_output=True, text=True)

    def manifest(self):
        return json.loads((self.out / "manifest.json").read_bytes())

    def test_fonts_bytes_provenance_and_no_overwrite(self):
        run = self.cli("--fonts-only")
        self.assertEqual(run.returncode, 0, run.stderr)
        m = self.manifest()
        font = b"\0\1\0\0" + b"615960"
        path = "fonts/frizqt__.ttf"
        self.assertEqual((self.out / path).read_bytes(), font)
        self.assertEqual(m["files"][path]["sha256"], hashlib.sha256(font).hexdigest())
        self.assertEqual(m["files"][path]["file_data_ids"], [615960])
        self.assertIsNone(m["inputs"]["615960"]["casc_content_key"])
        self.assertEqual(m["source"]["kind"], "decoded")
        self.assertEqual(m["missing"], {})
        self.assertIn("url('fonts/frizqt__.ttf')", (self.out / "fonts.css").read_text())
        self.assertEqual(self.out.stat().st_mode & 0o777, 0o700)
        snapshot = (self.out / "manifest.json").read_bytes()
        self.assertEqual(self.cli("--fonts-only").returncode, 1)
        self.assertEqual((self.out / "manifest.json").read_bytes(), snapshot)

    def test_kit_decodes_pixels_and_crops_atlas_by_member(self):
        self.put(897470, wdc([[0, 123]]))
        names = ["128-redbutton-left", "_128-redbutton-center", "128-redbutton-right", "waypoint-mappin-tracked"]
        self.put(897532, wdc([[0, 0, 1, 1, 1, i, i + 1, 0, 1] for i in range(4)], names))
        self.put(123, blp(bytes.fromhex("0a141eff 32465a80 123456ff 123456ff"), size=(4, 1), encoding=3))
        # Palette index 1 with a packed four-bit alpha value of 8.
        palette = bytes.fromhex("00000000 33221100") + bytes(1016)
        self.put(130724, blp(b"\x01\x08", size=(1, 1), encoding=1, alpha=4, palette=palette))
        # BC1 block with endpoint RGB565 0xf800 and every pixel selecting it.
        self.put(130739, blp(bytes.fromhex("00f8 0000 00000000"), size=(4, 3), encoding=2))
        self.put(130750, blp(bytes.fromhex("8888888888888888 e007 0000 00000000"), size=(4, 4), encoding=2, alpha=4, mode=1))
        self.put(130751, blp(bytes.fromhex("660a000000000000 1f00 0000 00000000"), size=(4, 4), encoding=2, alpha=8, mode=7))
        strict = self.cli()
        self.assertEqual(strict.returncode, 1, strict.stderr)
        self.assertFalse(self.out.exists())
        partial = self.cli("--allow-missing")
        self.assertEqual(partial.returncode, 0, partial.stderr)
        with Image.open(self.out / "ui/kit/button_up_center.png") as im:
            self.assertEqual(im.size, (1, 1))
            self.assertEqual(im.getpixel((0, 0)), (90, 70, 50, 128))
        with Image.open(self.out / "ui/kit/focus_gold.png") as im:
            self.assertEqual(im.getpixel((0, 0)), (17, 34, 51, 136))
        with Image.open(self.out / "ui/kit/focus_white.png") as im:
            self.assertEqual(im.size, (4, 3))
            self.assertEqual(im.getpixel((3, 2)), (255, 0, 0, 255))
        with Image.open(self.out / "ui/kit/check_tick_disabled.png") as im:
            self.assertEqual(im.getpixel((3, 3)), (0, 255, 0, 136))
        with Image.open(self.out / "ui/kit/check_tick.png") as im:
            self.assertEqual(im.getpixel((3, 3)), (0, 0, 255, 102))
        alias = "ui/kit/map_waypoint_tracked.png"
        src = "ui/kit/map_pin.png"
        m = self.manifest()
        self.assertEqual(m["files"][alias]["alias_of"], src)
        self.assertEqual((self.out / alias).read_bytes(), (self.out / src).read_bytes())
        self.assertEqual(m["files"][src]["file_data_ids"], [123])
        self.assertEqual(m["files"][src]["source_box"], [3, 0, 4, 1])
        self.assertIn("897532", m["inputs"])
        self.assertIn("ui/kit/scene_7950679.png", m["missing"])
        self.assertFalse((self.out / "ui/kit/scene_7950679.png").exists())

    def test_missing_core_font_does_not_publish(self):
        self.put(615958, b"BLTE")
        run = self.cli("--fonts-only", "--allow-missing")
        self.assertEqual(run.returncode, 1, run.stderr)
        self.assertIn("arialn.ttf", run.stderr)
        self.assertFalse(self.out.exists())
        self.assertEqual(list(self.root.iterdir()), [self.decoded])

    def test_native_protocol_adapter_rejects_bad_content_key(self):
        marker = ("Branch!STRING:0|Active!DEC:1|Build Key!HEX:16|CDN Key!HEX:16|Version!STRING:0|Product!STRING:0\n"
                  f"us|1|{'a' * 32}|{'b' * 32}|1.2.3.4|wowf\n")
        (self.decoded / ".build.info").write_text(marker)
        helper = self.root / "fake-helper"
        helper.write_text(f"#!{sys.executable}\n" + """import hashlib, pathlib, sys
root = pathlib.Path(sys.argv[1])
assert sys.argv[2:] == ['2', '']
print('ready', flush=True)
for row in sys.stdin:
    data = (root / row.strip()).read_bytes()
    key = hashlib.md5(data).hexdigest() if not (root / 'damage').exists() else '0' * 32
    print(f'ok {len(data)} {key}', flush=True)
    sys.stdout.buffer.write(data)
    sys.stdout.flush()
""")
        helper.chmod(0o755)
        source = ("--install", str(self.decoded), "--helper", str(helper))
        res = self.cli("--fonts-only", source=source)
        self.assertEqual(res.returncode, 0, res.stderr)
        m = self.manifest()
        self.assertEqual(m["source"]["build_info_sha256"], hashlib.sha256(marker.encode()).hexdigest())
        self.assertEqual(m["inputs"]["615960"]["casc_content_key"], hashlib.md5(b"\0\1\0\x00615960").hexdigest())
        (self.decoded / "damage").touch()
        self.out = self.root / "bad-pack"
        res = self.cli("--fonts-only", source=source)
        self.assertEqual(res.returncode, 1, res.stderr)
        self.assertIn("CASC content key mismatch", res.stderr)
        self.assertFalse(self.out.exists())


if __name__ == "__main__":
    unittest.main()
