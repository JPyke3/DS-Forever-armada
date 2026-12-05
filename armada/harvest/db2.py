"""Read the scalar WDC5 fields used by DSF's UI atlas (upstream Db2.kt)."""

from struct import unpack_from


def rows(data, fields, *, strings=()):
    """Yield (record ID, {field index: value}) for fixed records in clear sections."""
    if len(data) < 204 or data[:4] != b"WDC5":
        raise ValueError("not WDC5")
    count, physical, stride = unpack_from("<III", data, 136)
    flags, id_field = unpack_from("<HH", data, 172)
    total, _, _, info_size, common_size, palette_size, nsec = unpack_from("<7I", data, 176)
    start = 204 + nsec * 40 + physical * 4
    base = start + info_size + palette_size + common_size
    if (flags & 1 or not 0 < stride <= 4096 or info_size != total * 24
            or base > len(data) or not nsec or max(fields) >= total):
        raise ValueError("unsupported WDC5 header")

    sections = [unpack_from("<Q8I", data, 204 + i * 40) for i in range(nsec)]
    first = sections[0][1]
    for every in (False, True):
        end = base
        for tact, _, _, _, _, ids, _, _, _ in sections:
            if tact and (ids or every):
                if end + 4 > first or end + 4 > len(data):
                    end = -1
                    break
                size = unpack_from("<I", data, end)[0] * 4
                if ids and ids != size:
                    end = -1
                    break
                end += 4 + size
        if end == first:
            break
    else:
        raise ValueError("WDC5 metadata does not end at the first section")

    formats = []
    pa, co = start + info_size, start + info_size + palette_size
    for i in range(total):
        bit, width, extra, kind, default, _, _ = unpack_from("<HH5I", data, start + i * 24)
        table = None
        if kind == 2:
            if extra % 8 or co + extra > base:
                raise ValueError("invalid WDC5 common data")
            if i in fields:
                table = dict(unpack_from("<II", data, p) for p in range(co, co + extra, 8))
            co += extra
        elif kind in (3, 4):
            if extra % 4 or pa + extra > start + info_size + palette_size:
                raise ValueError("invalid WDC5 palette")
            table = pa, extra
            pa += extra
        formats.append((bit, width, kind, default, table))

    for tact, pos, nrec, str_size, _, ids, relationships, sparse, copies in sections:
        if tact or not nrec:
            continue
        str_pos = pos + nrec * stride
        id_pos = str_pos + str_size
        if (sparse or ids not in (0, nrec * 4) or pos < first or nrec > count
                or id_pos + ids + relationships + copies * 8 > len(data)):
            raise ValueError("unsupported or truncated WDC5 section")

        for row in range(nrec):
            record = int.from_bytes(data[pos + row * stride:pos + (row + 1) * stride], "little")

            def scalar(index, rid):
                bit, width, kind, default, table = formats[index]
                if kind == 2:
                    return table.get(rid, default) if table else default
                if not 0 <= width <= 32 or bit + width > stride * 8:
                    raise ValueError(f"invalid WDC5 scalar field {index}")
                value = (record >> bit) & ((1 << width) - 1)
                if kind == 3:
                    lower, size = table
                    if value * 4 >= size:
                        raise ValueError("WDC5 palette index outside field")
                    return unpack_from("<I", data, lower + value * 4)[0]
                if kind == 5 and width and value & (1 << (width - 1)):
                    return value - (1 << width)
                if kind not in (0, 1, 5):
                    raise ValueError(f"unsupported WDC5 field storage {kind}")
                return value

            if ids:
                rid = unpack_from("<I", data, id_pos + row * 4)[0]
            elif id_field < total and formats[id_field][2] != 2:
                rid = scalar(id_field, None)
            else:
                raise ValueError("unsupported WDC5 record IDs")
            values = {i: scalar(i, rid) for i in fields}
            for i in strings:
                value = values[i]
                offset = value + (row - count) * stride + formats[i][0] // 8
                if not value:
                    values[i] = ""
                else:
                    end = data.find(b"\0", str_pos + offset, id_pos) if 0 <= offset < str_size else -1
                    values[i] = data[str_pos + offset:end].decode("utf-8") if end >= 0 else ""
            yield rid, values
