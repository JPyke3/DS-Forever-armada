#!/usr/bin/env python3
"""Read-only respec-casc-read double for a disposable Dungeon Journal session."""
import hashlib
import struct
import sys


def table(fields, rows):
    stride = fields * 4
    start = 244 + fields * 28
    data = bytearray(start + len(rows) * stride)
    data[:4] = b"WDC5"
    struct.pack_into("<III", data, 136, len(rows), fields, stride)
    struct.pack_into("<I", data, 176, fields)
    struct.pack_into("<I", data, 188, fields * 24)
    struct.pack_into("<I", data, 200, 1)
    struct.pack_into("<II", data, 212, start, len(rows))
    struct.pack_into("<I", data, 228, len(rows) * 4)
    for field in range(fields):
        struct.pack_into("<HH", data, 244 + fields * 4 + field * 24, field * 32, 32)
    strings = bytearray()
    for row, (_, values) in enumerate(rows):
        for field, value in values.items():
            offset = start + row * stride + field * 4
            if isinstance(value, str):
                strings += value.encode() + b"\0"
                value = len(data) + len(strings) - len(value.encode()) - 1 - offset
            struct.pack_into("<I", data, offset, value)
    struct.pack_into("<I", data, 220, len(strings))
    return data + strings + b"".join(struct.pack("<I", key) for key, _ in rows)


def blob(fid):
    if fid == 1349477:
        return table(22, [
            (33, {1: "Test Keep", 8: 1, 10: 209}),
            (34, {1: "Other Keep", 8: 1, 10: 209}),
            (36, {1: "Outdoor", 8: 0, 10: 1581}),
            (389, {1: "Ember Hall", 8: 1}),
            (7001, {1: "Sunken City", 8: 1, 10: 16544}),
            (7002, {1: "Old Capital", 8: 1, 10: 16611}),
            (7003, {1: "Marsh Dig", 8: 1, 10: 16732}),
            (7004, {1: "Ancient Hall", 8: 1, 10: 16919}),
        ])
    if fid == 1353545:
        return table(3, [(2437, {2: 389}), (209, {2: 389}), (1581, {2: 36})])
    if fid == 1355528:
        return table(1, [(13073, {0: "Entry Hall"}), (13093, {0: "Upper Gallery"})])
    if 448226 <= fid <= 448249 or 449736 <= fid <= 449747:
        header = bytearray(148)
        header[:9] = b"BLP2\1\0\0\0\3"
        struct.pack_into("<III", header, 12, 256, 256, len(header))
        struct.pack_into("<I", header, 84, 256 * 256 * 4)
        return header + bytes([fid % 125, 54, 44, 255]) * (256 * 256)
    return None


print("ready", flush=True)
for line in sys.stdin:
    payload = blob(int(line))
    if payload:
        print("ok", len(payload), hashlib.md5(payload).hexdigest(), flush=True)
        sys.stdout.buffer.write(payload)
        sys.stdout.buffer.flush()
    else:
        print("error missing fixture", flush=True)
