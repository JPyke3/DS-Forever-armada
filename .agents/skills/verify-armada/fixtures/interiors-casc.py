#!/usr/bin/env python3
"""Read-only respec-casc-read double and position records for an interior map session."""

import hashlib
import json
import math
import struct
import sys

MAP = 1429
WDT, GLOBAL_WDT, OBJ, ROOT, GROUP, TERRAIN, ART = range(8100000, 8100007)
GLOBAL_ROOT = 8100007
WMO = 70000
ORIGIN = 32 * 1600 / 3
NORTH, WEST, YAW = -96, 160, math.radians(35)


def chunk(name, data):
    return name[::-1].encode("ascii") + struct.pack("<I", len(data)) + data


def world(x, y):
    c, s = math.cos(YAW), math.sin(YAW)
    return NORTH - c * x + s * y, WEST - s * x - c * y


def placement(fid, uid, anchor):
    north, west = anchor
    x, y = ORIGIN - west, ORIGIN - north
    bounds = x - 32, 0, y - 32, x + 32, 12, y + 32
    return struct.pack("<II12f4H", fid, uid, x, 0, y, 0, 35, 0, *bounds, 8, 0, 0, 0)


def wdt(global_map):
    if global_map:
        return chunk("MPHD", struct.pack("<I", 1)) + chunk("MODF", placement(GLOBAL_ROOT, 17, (NORTH, WEST)))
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
            + chunk("GFID", struct.pack("<I", GROUP)))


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
        return chunk("MODF", placement(ROOT, 17, (NORTH, WEST)) + placement(8100008, 18, world(90, 50)))
    if fid in (ROOT, GLOBAL_ROOT):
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


def pose(sequence, x, y, indoors, continent=0):
    wx, wy = world(x, y)
    place = {
        "ok": True, "mapID": MAP, "zone": "Fixture Hall", "cont": continent,
        "wx": wx, "wy": wy, "x": (200 - wy) / 100, "y": (-60 - wx) / 100,
        "rect": {"c": continent, "t": -60, "b": -160, "l": 200, "r": 100},
        "indoors": indoors, "facing": 0.15,
    }
    if sequence == 1:
        doc = {"type": "full", "player": {"name": "Fixturewalker"}, "map": place}
    else:
        doc = {"type": "pos", "map": place}
    print(f"[N][Lua] WCB1|{sequence}|1/1|{json.dumps(doc, separators=(',', ':'))}")


if __name__ == "__main__":
    if len(sys.argv) >= 6 and sys.argv[1] == "--pose":
        sequence, x, y, indoors, *continent = sys.argv[2:]
        pose(int(sequence), float(x), float(y), indoors == "inside", *(int(c) for c in continent))
    else:
        cascread()
