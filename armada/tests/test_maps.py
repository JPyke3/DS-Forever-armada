import json
from pathlib import Path
import struct
import sys
from tempfile import TemporaryDirectory
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from maps import TerrainError, WorldPoint, open_terrain


ADT = 533.33333
CONTINENT = 7
UI_MAP = 101
WDT = 10001


def map_db2():
    # WDC5 with an external record ID and a palette-indexed Map.WdtFileDataID.
    table = bytearray(204)
    table[:4] = b"WDC5"
    fields, stride = 22, 4
    struct.pack_into("<III", table, 136, 1, fields, stride)
    struct.pack_into("<HH7I", table, 172, 0, 0xffff, fields, 0, 0, fields * 24, 0, 4, 1)
    first = len(table) + 40 + fields * (4 + 24) + 4
    table += struct.pack("<Q8I", 0, first, 1, 0, first + stride, 4, 0, 0, 0)
    table += bytes(fields * 4 + 21 * 24)
    table += struct.pack("<HH5I", 3, 1, 4, 3, 0, 0, 0)
    table += struct.pack("<III", WDT, 0, CONTINENT)
    return table


def wdt(tiles):
    maid = bytearray(64 * 64 * 32)
    for (col, row), fid in tiles.items():
        struct.pack_into("<8I", maid, (row * 64 + col) * 32, *([80000] * 7), fid)
    return b"REVM\x04\0\0\0\x12\0\0\0" + struct.pack("<4sI", b"DIAM", len(maid)) + maid


def blp(rgb):
    texture = bytearray(148)
    texture[:12] = b"BLP2\x01\0\0\0\x03\x08\0\0"
    struct.pack_into("<3I", texture, 12, 4, 4, 148)
    struct.pack_into("<I", texture, 84, 64)
    return texture + bytes((*rgb[::-1], 0)) * 16


def red_dxt1():
    texture = bytearray(148)
    texture[:12] = b"BLP2\x01\0\0\0\x02\0\0\0"
    struct.pack_into("<3I", texture, 12, 4, 4, 148)
    struct.pack_into("<I", texture, 84, 8)
    return texture + struct.pack("<HHI", 0xf800, 0, 0)


HELPER = f"""#!{sys.executable}
import hashlib
from pathlib import Path
import sys

_, install, locale, cache = sys.argv
assert locale == '2' and not cache
root = Path(install)
print('ready', flush=True)
for line in sys.stdin:
    fid = int(line)
    try:
        data = (root / str(fid)).read_bytes()
    except FileNotFoundError:
        print('error asset is not resident', flush=True)
        continue
    key = hashlib.md5(data, usedforsecurity=False).hexdigest()
    if (root / 'wrong-key').exists():
        key = '0' * 32
    print(f'ok {{len(data)}} {{key}}', flush=True)
    sys.stdout.buffer.write(data)
    sys.stdout.buffer.flush()
"""


class TerrainTest(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.helper = self.root / "dsf-casc-read"
        self.helper.write_text(HELPER)
        self.helper.chmod(0o700)
        self.recipe = self.root / "recipe.json"
        rect = [CONTINENT, 4 * ADT, 0, 0, -8 * ADT]
        self.recipe.write_text(json.dumps({"rects": {UI_MAP: rect, 102: rect}, "assign": {102: [[]]}}))
        self.asset(1349477, map_db2())
        self.asset(WDT, wdt({(33, 28): 10002, (34, 28): 10003, (33, 29): 10004, (34, 29): 10005}))
        self.asset(10002, red_dxt1())
        self.asset(10003, blp((0, 255, 0)))
        self.asset(10004, blp((0, 0, 255)))

    def asset(self, fid, data):
        (self.root / str(fid)).write_bytes(data)

    def open(self):
        return open_terrain(self.root, helper=self.helper, recipe=self.recipe)

    def test_live_minimap_aligns_art_and_marker(self):
        with self.open() as terrain:
            frame = terrain.render(UI_MAP, .25, .25, (80, 40), yards_across=ADT)
            player = terrain.project(UI_MAP, .25, .25)
            marker = terrain.project(UI_MAP, .24, .30)
        self.assertEqual(player, WorldPoint(CONTINENT, 3 * ADT, -2 * ADT))
        self.assertEqual(frame.image.size, (80, 40))
        self.assertEqual(frame.pixel(player), (40, 20))
        self.assertAlmostEqual(frame.pixel(marker)[0], 33.6)
        self.assertAlmostEqual(frame.pixel(marker)[1], 36)
        self.assertIsNone(frame.pixel(WorldPoint(0, 0, 0)))
        self.assertEqual(frame.image.getpixel((20, 10)), (255, 0, 0, 255))
        self.assertEqual(frame.image.getpixel((60, 10)), (0, 255, 0, 255))
        self.assertEqual(frame.image.getpixel((33, 36)), (0, 0, 255, 255))
        self.assertEqual(frame.image.getpixel((60, 30)), (0, 0, 0, 0))

    def test_world_position_needs_no_recipe(self):
        with open_terrain(self.root, helper=self.helper) as terrain:
            frame = terrain.render_world(WorldPoint(CONTINENT, 3.5 * ADT, -1.5 * ADT), (32, 32))
        self.assertEqual(frame.image.getpixel((16, 16)), (255, 0, 0, 255))

    def test_unavailable_terrain_has_no_frame(self):
        with self.open() as terrain:
            self.assertIsNone(terrain.render(12345, .25, .25, (80, 40)))
            self.assertIsNone(terrain.render(102, .25, .25, (80, 40)))
            self.assertIsNone(terrain.render(UI_MAP, float("nan"), .25, (80, 40)))
            self.assertIsNone(terrain.render_world(WorldPoint(999, 0, 0), (80, 40)))
            self.assertIsNone(terrain.render_world(WorldPoint(CONTINENT, 0, 0), (80, 40)))
            self.assertIsNone(terrain.render_world(WorldPoint(CONTINENT, 100 * ADT, 0), (80, 40)))
            with self.assertRaises(ValueError):
                terrain.render_world(WorldPoint(CONTINENT, 0, 0), (20, 200), yards_across=ADT)

    def test_truncated_wdt_is_an_error_not_unavailable_terrain(self):
        self.asset(WDT, wdt({})[:-1])
        with self.open() as terrain, self.assertRaises(TerrainError):
            terrain.render(UI_MAP, .25, .25, (80, 40))

    def test_rejects_invalid_helper_content_key(self):
        (self.root / "wrong-key").touch()
        with self.open() as terrain, self.assertRaises(TerrainError):
            terrain.render(UI_MAP, .25, .25, (80, 40))


if __name__ == "__main__":
    unittest.main()
