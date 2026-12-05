"""Decode the top BLP2 mip and apply the DSF kit's image operations."""

from struct import unpack_from

from PIL import Image, ImageDraw


def blp(data):
    if len(data) < 148 or data[:8] != b"BLP2\x01\0\0\0":
        raise ValueError("expected a BLP2 texture")
    encoding, alpha, mode = data[8:11]
    w, h, offset = unpack_from("<III", data, 12)
    size = unpack_from("<I", data, 84)[0]
    if not (0 < w <= 8192 and 0 < h <= 8192 and 148 <= offset <= len(data) - size):
        raise ValueError("invalid BLP2 mip bounds")
    mip = memoryview(data)[offset:offset + size]
    n = w * h
    if encoding == 3 and size == 4 * n:
        return Image.frombytes("RGBA", (w, h), mip, "raw", "BGRA")
    if encoding == 2 and mode in (0, 1, 7):
        bcn = {0: 1, 1: 2, 7: 3}[mode]
        if size != ((w + 3) // 4) * ((h + 3) // 4) * (8 if bcn == 1 else 16):
            raise ValueError("invalid BLP2 DXT mip size")
        im = Image.frombytes("RGBA", (w, h), mip, "bcn", bcn)
        if bcn == 1 and not alpha:
            im.putalpha(255)
        return im
    if encoding == 1 and alpha in (0, 1, 4, 8) and offset >= 1172 and size == n + (n * alpha + 7) // 8:
        im = Image.frombytes("P", (w, h), mip[:n])
        im.putpalette(data[148:1172], "BGRX")
        im = im.convert("RGBA")
        if alpha == 8:
            im.putalpha(Image.frombytes("L", (w, h), mip[n:]))
        elif alpha:
            mask = (1 << alpha) - 1
            expanded = bytes(((v >> shift) & mask) * (255 // mask)
                             for v in mip[n:] for shift in range(0, 8, alpha))
            im.putalpha(Image.frombytes("L", (w, h), expanded[:n]))
        return im
    raise ValueError(f"unsupported or invalid BLP2 encoding {encoding}, alpha {alpha}/{mode}")


def resize(im, size):
    return im.resize(size, Image.Resampling.LANCZOS)


def scene(im, focus):
    painting = im.convert("RGB").crop((0, 272, im.width, 1412))
    im = resize(painting, (int(painting.width * 1080 / painting.height), 1080))
    x = int((im.width - 1240) * focus)
    return im.crop((x, 0, x + 1240, 1080))


def round_pin(icon, ring, size):
    k = 4
    big = size * k
    r_in, r_out = 15.5 * big / 50, 21.0 * big / 50
    ring = resize(ring, (big, big))
    alpha = ring.getchannel("A")
    ImageDraw.Draw(alpha).ellipse((big / 2 - r_in, big / 2 - r_in, big / 2 + r_in, big / 2 + r_in), fill=0)
    ring.putalpha(alpha)
    d = int(2 * (r_in + 2 * k))
    w, h = icon.size
    inner = resize(icon.crop((int(w * .08), int(h * .08), int(w * .92), int(h * .92))), (d, d))
    mask = Image.new("L", (d, d))
    ImageDraw.Draw(mask).ellipse((0, 0, d - 1, d - 1), fill=255)
    out = Image.new("RGBA", (big, big))
    out.paste(inner, ((big - d) // 2,) * 2, mask)
    out.alpha_composite(ring)
    c = int(big / 2 - r_out - k)
    return resize(out.crop((c, c, big - c, big - c)), (size, size))
