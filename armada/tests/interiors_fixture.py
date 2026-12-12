#!/usr/bin/env python3
"""Synthetic game files and position records for the native and companion map tests."""

import hashlib
import json
import math
import struct
import subprocess
import sys
import zlib

MAP = 1429
WDT, GLOBAL_WDT, OBJ, ROOT, GROUP, TERRAIN, ART = range(8100000, 8100007)
CITY_ROOT = 7801267
WMO = 70000
ORIGIN = 32 * 1600 / 3
NORTH, WEST, YAW = -96, 160, math.radians(35)


def chunk(name, data):
    return name[::-1].encode("ascii") + struct.pack("<I", len(data)) + data


def world(x, y):
    c, s = math.cos(YAW), math.sin(YAW)
    return NORTH - c * x + s * y, WEST - s * x - c * y


def modf(fid):
    x, y = ORIGIN - WEST, ORIGIN - NORTH
    bounds = x - 32, 0, y - 32, x + 32, 12, y + 32
    return chunk("MODF", struct.pack("<II12f4H", fid, 17, x, 0, y, 0, 35, 0, *bounds, 8, 0, 0, 0))


def wdt(global_map):
    if global_map:
        return chunk("MPHD", struct.pack("<I", 1)) + modf(CITY_ROOT)
    main, maid = bytearray(4096 * 8), bytearray(4096 * 32)
    for row in (31, 32):
        for col in (31, 32):
            index = row * 64 + col
            struct.pack_into("<I", main, index * 8, 1)
            struct.pack_into("<I", maid, index * 32 + 4, OBJ)
            struct.pack_into("<I", maid, index * 32 + 28, TERRAIN)
    return chunk("MPHD", struct.pack("<I", 512)) + chunk("MAIN", main) + chunk("MAID", maid)


BOX = (0, 0, 0, 24, 18, 12)


def root():
    header = bytearray(64)
    struct.pack_into("<I", header, 4, 1)
    struct.pack_into("<I", header, 32, WMO)
    return (chunk("MOHD", header)
            + chunk("MOGI", struct.pack("<I6fI", 0x2000, *BOX, 0))
            + chunk("GFID", struct.pack("<I", GROUP))
            + chunk("MOPV", struct.pack("<12f", 24, 5, 0, 24, 9, 0, 24, 9, 3, 24, 5, 3))
            + chunk("MOPT", struct.pack("<HH4f", 0, 4, 1, 0, 0, -24))
            + chunk("MOPR", struct.pack("<HHhH", 0, 0, 1, 0)))


def group():
    vertices, triangles = [], []

    def quad(a, b, c, d):
        i = len(vertices)
        vertices.extend([a, b, c, d])
        triangles.extend([(i, i + 1, i + 2), (i, i + 2, i + 3)])

    def horizontal(x0, y0, x1, y1, z):
        quad((x0, y0, z), (x1, y0, z), (x1, y1, z), (x0, y1, z))

    horizontal(0, 0, 24, 18, 0)
    horizontal(0, 0, 18, 13, 6)
    horizontal(0, 13, 9, 18, 6)
    quad((9, 13, 6), (23, 13, 0), (23, 18, 0), (9, 18, 6))
    quad((0, 0, 12), (0, 18, 12), (24, 18, 12), (24, 0, 12))
    for a, b in [((0, 0), (24, 0)), ((24, 0), (24, 5)), ((24, 9), (24, 18)), ((24, 18), (0, 18)), ((0, 18), (0, 0))]:
        for i in range(5):
            def edge(t):
                return a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])

            p, q = edge(i / 5), edge((i + 1) / 5)
            quad((*p, 0), (*q, 0), (*q, 12), (*p, 12))

    header = bytearray(68)
    struct.pack_into("<I6f", header, 8, 0x2000, *BOX)
    return chunk("MOGP", header
                 + chunk("MOVT", b"".join(struct.pack("<3f", *v) for v in vertices))
                 + chunk("MOVI", b"".join(struct.pack("<3H", *t) for t in triangles))
                 + chunk("MOPY", b"\x08\x00" * len(triangles)))


def table(fields, records, related=None):
    stride = fields * 4
    start = 244 + fields * 28
    n = len(records)
    data = bytearray(start + n * stride)
    data[:4] = b"WDC5"
    struct.pack_into("<III", data, 136, n, fields, stride)
    struct.pack_into("<I", data, 176, fields)
    struct.pack_into("<I", data, 188, fields * 24)
    struct.pack_into("<I", data, 200, 1)
    struct.pack_into("<II", data, 212, start, n)
    struct.pack_into("<I", data, 228, n * 4)
    for field in range(fields):
        struct.pack_into("<HH", data, 244 + fields * 4 + field * 24, field * 32, 32)
    for i, (_, values) in enumerate(records):
        for field, value in values.items():
            struct.pack_into("<I", data, start + i * stride + field * 4, value)
    ids = b"".join(struct.pack("<I", rid) for rid, _ in records)
    relationships = b""
    if related is not None:
        relationships = struct.pack("<III", len(related), min(related), max(related))
        relationships += b"".join(struct.pack("<II", parent, row) for row, parent in enumerate(related))
        struct.pack_into("<I", data, 232, len(relationships))
    return data + ids + relationships


def blp(width, height, rgba):
    header = bytearray(148)
    header[:9] = b"BLP2\1\0\0\0\3"
    struct.pack_into("<III", header, 12, width, height, len(header))
    struct.pack_into("<I", header, 84, width * height * 4)
    return header + bytes([rgba[2], rgba[1], rgba[0], rgba[3]]) * (width * height)


def blob(fid):
    if fid == 1349477:
        return table(22, [(0, {21: WDT}), (123, {21: GLOBAL_WDT})])
    if fid == 1323241:
        return table(4, [(1, {0: 0, 1: 0, 2: 256, 3: ART})], [WMO])
    if fid in (WDT, GLOBAL_WDT):
        return wdt(fid == GLOBAL_WDT)
    if fid == OBJ:
        return modf(ROOT)
    if fid in (ROOT, CITY_ROOT):
        return root()
    if fid == GROUP:
        return group()
    if fid == TERRAIN:
        return blp(512, 512, (32, 72, 52, 255))
    if fid == ART:
        return blp(28, 18, (40, 110, 150, 255))
    return None


def cascread():
    print("ready", flush=True)
    for line in sys.stdin:
        payload = blob(int(line))
        if payload is None:
            print("error missing fixture", flush=True)
        else:
            print("ok", len(payload), hashlib.md5(payload).hexdigest(), flush=True)
            sys.stdout.buffer.write(payload)
            sys.stdout.buffer.flush()


def native(exe, *args):
    with subprocess.Popen([exe, *map(str, args)], stdin=subprocess.PIPE, stdout=subprocess.PIPE) as child:
        while True:
            line = child.stdout.readline().decode("ascii").split()
            assert len(line) == 2, f"unexpected helper response: {line}"
            verb, value = line[0], int(line[1])
            if verb == "read":
                data = blob(value)
                if data:
                    child.stdin.write(f"ok {len(data)}\n".encode("ascii") + data)
                else:
                    child.stdin.write(b"missing\n")
                child.stdin.flush()
            else:
                assert verb == "done", line
                data = child.stdout.read(value)
                assert len(data) == value
                child.stdin.close()
                assert child.wait(timeout=5) == 0
                return data


def unpack(data):
    size, = struct.unpack_from("<I", data)
    metadata = json.loads(data[4:4 + size])
    offset = 4 + size
    files = {}
    while offset < len(data):
        name_size, size = struct.unpack_from("<II", data, offset)
        start = offset + 8 + name_size
        name = data[offset + 8:start].decode("ascii")
        files[name] = data[start:start + size]
        offset = start + size
    assert offset == len(data)
    return metadata, files


def verify(exe):
    q = world(7, 7)
    old = json.loads(native(exe, "discover", WDT, *q))
    city = json.loads(native(exe, "discover", GLOBAL_WDT, *q))
    assert len(old) == len(city) == 1
    for candidates, fid in ((old, ROOT), (city, CITY_ROOT)):
        unit, = candidates
        assert unit["fid"] == fid and unit["uid"] == 17 and unit["dset"] == 0
        assert abs(unit["north"] - NORTH) < .002 and abs(unit["west"] - WEST) < .002
        assert abs(unit["yaw"] - YAW) < .0001 and unit["box"] == [0, 24, 0, 18]
    assert "_r" in city[0]["key"]
    assert json.loads(native(exe, "discover", WDT, *world(90, 90))) == []
    for unit in [old[0], city[0]]:
        data = native(exe, "bake", unit["fid"], unit["dset"], unit["key"])
        assert data == native(exe, "bake", unit["fid"], unit["dset"], unit["key"])
        meta, files = unpack(data)
        levels = meta["levels"]
        assert len(levels) == 2, [level["zlo"] for level in levels]
        assert [round(lv["z0"]) for lv in levels] == [0, 6]
        for level in levels:
            png = files[level["img"]]
            assert png[:8] == b"\x89PNG\r\n\x1a\n"
            assert struct.unpack_from(">II", png, 16) == (level["w"], level["h"])
        grid = meta["grid"]
        raw = zlib.decompress(files[grid["file"]])
        slots = grid.get("slots", 4)
        assert len(raw) == grid["nx"] * grid["ny"] * slots

        def layers(x, y):
            i = math.floor((x - grid["lx0"]) / grid["cell"])
            j = math.floor((y - grid["ly0"]) / grid["cell"])
            start = (j * grid["nx"] + i) * slots
            return [round(grid["zmin"] + (b - 1) * grid["zscale"]) for b in raw[start:start + slots] if b]

        assert layers(7, 7) == [0, 6]
        assert layers(21, 7) == [0]
        assert layers(16, 15) == [0, 3]
        assert meta["stairs"][0]["levels"] == [0, 1]
        print(f'{unit["key"]}: two floors, linked stair, stacked and ramp cells, byte-identical rebake')


def pose(sequence, x, y, indoors):
    wx, wy = world(x, y)
    place = {
        "ok": True, "mapID": MAP, "zone": "Fixture Hall", "cont": 0,
        "wx": wx, "wy": wy, "x": (200 - wy) / 100, "y": (-60 - wx) / 100,
        "rect": {"c": 0, "t": -60, "b": -160, "l": 200, "r": 100},
        "indoors": indoors, "facing": 0.15,
    }
    if sequence == 1:
        doc = {"type": "full", "player": {"name": "Fixturewalker"}, "map": place}
    else:
        doc = {"type": "pos", "map": place}
    print(f"[N][Lua] WCB1|{sequence}|1/1|{json.dumps(doc, separators=(',', ':'))}")


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--verify":
        verify(sys.argv[2])
    elif len(sys.argv) == 6 and sys.argv[1] == "--pose":
        pose(int(sys.argv[2]), float(sys.argv[3]), float(sys.argv[4]), sys.argv[5] == "inside")
    else:
        cascread()
