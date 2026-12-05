#!/usr/bin/env python3
"""Build a private DS Forever UI asset pack from WoW Forever file data IDs."""

import argparse
from collections import defaultdict
from contextlib import contextmanager
import csv
from dataclasses import dataclass
from hashlib import md5, sha256
import io
import json
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory

from PIL import Image

import db2
import pixels

UPSTREAM = "91c027c060e8e23276e984baf8b90d6b9f2d8442"
RECIPE_HASH = "968de13b3883d2c244f4afd4a368565dbbbd3e66747aa1a2ee2912f4d1a627d0"
RECIPE = Path(__file__).with_name("kit.json")
LIMIT = 256 << 20
KIT = "ui/kit/"
FONTS = {"morpheus.ttf": "DSF Title", "frizqt__.ttf": "DSF Body", "arialn.ttf": "DSF Numbers"}
CORE = {KIT + f"button_up_{part}.png" for part in ("left", "center", "right")}
CORE.update("fonts/" + name for name in FONTS)
RIGHTS = "Game art and fonts retain their original rights. Private local use only; do not redistribute."


class HarvestError(Exception):
    pass


@dataclass(frozen=True)
class Blob:
    data: bytes
    ckey: str | None


@dataclass(frozen=True)
class Part:
    fid: int
    box: tuple | None = None


@dataclass(frozen=True)
class Piece:
    path: str
    part: Part
    cut: tuple | None = None
    scale: float = 1.0
    trim: bool = False
    scene: float | None = None
    grid: tuple | None = None
    ring_size: int = 0


def metadata(root):
    marker = root / ".build.info"
    with marker.open("rb") as f:
        raw = f.read((1 << 20) + 1)
    if len(raw) > 1 << 20:
        raise HarvestError("oversized .build.info")
    reader = csv.reader(io.StringIO(raw.decode("utf-8-sig")), delimiter="|")
    columns = [key.split("!", 1)[0] for key in next(reader, ())]
    rows = [dict(zip(columns, row)) for row in reader]
    active = [row for row in rows if row.get("Active") == "1" and row.get("Product") == "wowf"]
    if len(active) != 1:
        raise HarvestError("expected one active wowf row in .build.info")
    row = active[0]
    result = {"product": "wowf", "version": row.get("Version"), "branch": row.get("Branch"),
              "build_info_sha256": sha256(raw).hexdigest(), "streamed": (root / ".ds-streamed").exists()}
    for column, key in (("Build Key", "build_key"), ("CDN Key", "cdn_key")):
        value = row.get(column, "").lower()
        if not re.fullmatch(r"[a-f0-9]{32}", value):
            raise HarvestError(f"invalid {column} in .build.info")
        result[key] = value
    return result


@contextmanager
def reader(args):
    if args.decoded:
        def read(fid):
            with (args.decoded / str(fid)).open("rb") as f:
                data = f.read(LIMIT + 1)
            if not 0 < len(data) <= LIMIT:
                raise HarvestError("decoded input has an invalid size")
            return Blob(data, None)
        yield read
        return
    command = [str(args.helper.resolve()), str(args.install), str(args.locale), str(args.cache or "")]
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
        try:
            def line():
                header = proc.stdout.readline(8192)
                if not header.endswith(b"\n"):
                    raise HarvestError("CASC helper returned no complete response")
                return header.decode("utf-8", errors="replace").rstrip("\n")

            status = line()
            if status != "ready":
                raise HarvestError(status.removeprefix("error "))

            def read(fid):
                proc.stdin.write(f"{fid}\n".encode("ascii"))
                proc.stdin.flush()
                status = line()
                if status.startswith("error "):
                    raise HarvestError(status[6:])
                header = re.fullmatch(r"ok ([0-9]{1,9}) ([a-f0-9]{32})", status)
                if not header or not 0 < int(header[1]) <= LIMIT:
                    raise HarvestError("invalid CASC helper response")
                size, ckey = int(header[1]), header[2]
                data = proc.stdout.read(size)
                if len(data) != size or md5(data, usedforsecurity=False).hexdigest() != ckey:
                    raise HarvestError("CASC content key mismatch or short read")
                return Blob(data, ckey)

            yield read
        finally:
            proc.stdin.close()
            proc.stdout.close()
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
        if proc.returncode:
            raise HarvestError(f"CASC helper exited with status {proc.returncode}")


def atlas(recipe, read):
    tables = recipe["db2"]
    atlases = {rid: f[1] for rid, f in db2.rows(read(tables["atlas"]), (1,))}
    members = {}
    for _, f in db2.rows(read(tables["member"]), (0, 2, 3, 4, 5, 6, 7, 8), strings=(0,)):
        if (f[0] and f[2] in atlases and atlases[f[2]] > 0
                and f[6] - f[5] == f[3] > 0 and f[8] - f[7] == f[4] > 0):
            members[f[0].lower()] = Part(atlases[f[2]], (f[5], f[7], f[6], f[8]))
    if not members:
        raise HarvestError("no readable UI atlas members")
    return members


def plan(recipe, members, missing):
    jobs = []

    def add(name, part, prefix=KIT, **kwargs):
        path = prefix + name + ".png"
        if part is None:
            missing[path] = "member not in this build's UI atlas"
        else:
            jobs.append(Piece(path, part, **kwargs))

    def whole(table, prefix=KIT):
        for fid, name in table.items():
            add(name, Part(int(fid)), prefix)

    def crops(table, prefix=KIT):
        for name, (fid, *box) in table.items():
            add(name, Part(fid, tuple(box)), prefix)

    whole(recipe["textures"])
    whole(recipe["online"])
    whole({fid: "fid_" + fid for fid in recipe["byId"]})
    crops(recipe["crops"])
    whole(recipe["ui"]["textures"], "ui/")
    crops(recipe["ui"]["crops"], "ui/")
    for fid, focus in recipe["scenes"].items():
        add("scene_" + fid, Part(int(fid)), scene=focus)
    wanted = {key.lower(): name for key, name in recipe["members"].items()}
    for pattern, replacement in recipe["patterns"]:
        rx = re.compile(pattern)
        for member in sorted(members):
            if member not in wanted and (match := rx.search(member)):
                wanted[member] = match.expand(replacement)
    for member, name in wanted.items():
        scale = next((factor for pre, factor in recipe["scale"].items() if name.startswith(pre)), 1.0)
        add(name, members.get(member), cut=recipe["cuts"].get(name), scale=scale)
    mm = recipe["minimap"]
    for name, member in (mm["members"] | mm["profs"]).items():
        add(name, members.get(member.lower()), trim=name in mm["trim"])
    for name, member in mm["profsRound"].items():
        add(name, members.get(member.lower()), ring_size=mm["size"])
    for name, fid in mm["round"].items():
        add(name, Part(fid), ring_size=mm["size"])
    for name, fid in mm["textures"].items():
        add(name, Part(fid))
    for name, grid in mm["objectIcons"].items():
        add(name, Part(mm["objectIconsFid"]), grid=grid)
    for name, key in (("home_stone_tile", "tile"), ("home_stone_cracked", "cracked")):
        add(name, members.get(recipe["home"][key].lower()))
    return jobs, members.get(mm["ringFrom"].lower())


def render(im, job, ring):
    if box := job.part.box:
        l, t, r, b = box
        if not (0 < r - l <= 8192 and 0 < b - t <= 8192):
            raise HarvestError("crop dimensions outside 1..8192")
        im = im.crop(box)
    if job.cut:
        l, t, r, b = job.cut
        im = im.crop((l, t, r if r > 0 else im.width + r, b if b > 0 else im.height + b))
    if job.scale != 1.0:
        im = pixels.resize(im, tuple(round(n * job.scale) for n in im.size))
    if job.scene is not None:
        im = pixels.scene(im, job.scene)
    if job.trim:
        box = im.getchannel("A").point(lambda a: 255 if a > 24 else 0).getbbox()
        if box:
            im = im.crop(box)
    if job.grid:
        y, x = job.grid
        n = im.width // 8
        im = im.crop((x * n, y * n, (x + 1) * n, (y + 1) * n))
    if job.ring_size:
        if ring is None:
            raise HarvestError("minimap ring unavailable")
        im = pixels.round_pin(im, ring, job.ring_size)
    if not all(im.size):
        raise HarvestError("empty crop")
    return im


def build_pack(out, recipe, read, source, *, fonts_only=False, allow_missing=False):
    inputs, files, missing = {}, {}, {}

    def payload(fid):
        if not 0 < fid < 2**32:
            raise HarvestError("invalid file data ID")
        b = read(fid)
        entry = {"sha256": sha256(b.data).hexdigest(), "size": len(b.data), "casc_content_key": b.ckey}
        if inputs.setdefault(str(fid), entry) != entry:
            raise HarvestError(f"fid {fid} changed during harvest")
        return b.data

    def emit(path, data, fids=(), **extra):
        target = out / path
        if target.exists():
            raise HarvestError(f"duplicate output {path}")
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)
        files[path] = {"sha256": sha256(data).hexdigest(), "size": len(data), "file_data_ids": list(fids), **extra}

    for fid, name in recipe["fonts"].items():
        path = "fonts/" + name
        try:
            data = payload(int(fid))
            if data[:4] not in (b"\x00\x01\x00\x00", b"true", b"OTTO"):
                raise HarvestError("not an SFNT font")
            emit(path, data, (int(fid),))
        except (HarvestError, OSError) as exc:
            missing[path] = str(exc)

    if not fonts_only:
        try:
            members = atlas(recipe, payload)
        except (HarvestError, ValueError, OSError) as exc:
            raise HarvestError(f"cannot read the UI atlas: {exc}") from exc
        jobs, ring_part = plan(recipe, members, missing)
        by_fid = defaultdict(list)
        for job in jobs:
            by_fid[job.part.fid].append(job)
        ring = None
        if ring_part:
            try:
                ring = render(pixels.blp(payload(ring_part.fid)), Piece("", ring_part), None)
            except (HarvestError, ValueError, OSError) as exc:
                missing["minimap:ring"] = str(exc)
        for fid, group in sorted(by_fid.items()):
            try:
                im = pixels.blp(payload(fid))
            except (HarvestError, ValueError, OSError) as exc:
                for job in group:
                    missing[job.path] = f"fid {fid}: {exc}"
                continue
            for job in group:
                try:
                    result = render(im, job, ring)
                    with io.BytesIO() as data:
                        result.save(data, format="PNG")
                        ids = (fid,) if not job.ring_size else tuple(dict.fromkeys((fid, ring_part.fid)))
                        provenance = {"source_box": job.part.box} if job.part.box else {}
                        emit(job.path, data.getvalue(), ids, dimensions=result.size, **provenance)
                except (HarvestError, ValueError, OSError) as exc:
                    missing[job.path] = f"fid {fid}: {exc}"
        for name, original in recipe["also"].items():
            src, dst = (KIT + part + ".png" for part in (original, name))
            if src not in files:
                missing[dst] = f"alias source {src} is unavailable"
            else:
                entry = files[src]
                emit(dst, (out / src).read_bytes(), entry["file_data_ids"], dimensions=entry["dimensions"], alias_of=src)

    blocking = set(missing) if not allow_missing else set(missing) & CORE
    if blocking:
        details = "\n".join(f"  {path}: {missing[path]}" for path in sorted(blocking)[:12])
        raise HarvestError(f"{len(blocking)} required outputs missing; pack not published\n{details}")
    css = "\n".join(f"@font-face {{ font-family: '{family}'; src: url('fonts/{name}') format('truetype'); }}"
                    for name, family in FONTS.items() if "fonts/" + name in files)
    emit("fonts.css", (css + "\n").encode())
    manifest = {"schema": 1, "upstream": UPSTREAM, "recipe_sha256": RECIPE_HASH,
                "rights": RIGHTS, "source": source, "mode": "fonts" if fonts_only else "kit",
                "inputs": inputs, "files": files, "missing": missing,
                "pillow_version": Image.__version__}
    (out / "manifest.json").write_text(json.dumps(manifest, sort_keys=True, indent=2) + "\n", encoding="utf-8")
    return len(files), len(missing)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, epilog=RIGHTS)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--install", type=Path, help="user-owned game root containing .build.info")
    source.add_argument("--decoded", type=Path, help="directory of already decoded files named by decimal FileDataID")
    parser.add_argument("--cache", type=Path, help="optional read-only loose CDN cache for --install")
    parser.add_argument("--helper", type=Path, default=Path(__file__).with_name("dsf-casc-read"))
    parser.add_argument("--locale", type=lambda s: int(s, 0), default=2, help="CASC locale mask (default: 0x2/enUS)")
    parser.add_argument("--out", type=Path, required=True, help="new private directory; its parent must exist")
    parser.add_argument("--fonts-only", action="store_true", help="skip the kit and its DB2 atlas tables")
    parser.add_argument("--allow-missing", action="store_true", help="publish with non-core files omitted and listed in the manifest")
    args = parser.parse_args(argv)
    try:
        if args.decoded and args.cache:
            raise HarvestError("--cache requires --install")
        if not 0 < args.locale < 2**32:
            raise HarvestError("--locale must be a nonzero 32-bit mask")
        parent = args.out.parent.resolve(strict=True)
        out = parent / args.out.name
        if out.exists() or out.is_symlink():
            raise HarvestError(f"output already exists: {out}")
        for name in ("install", "decoded", "cache"):
            if path := getattr(args, name):
                path = path.resolve(strict=True)
                if not path.is_dir() or out.is_relative_to(path):
                    raise HarvestError(f"--{name} must be a directory outside the output tree")
                setattr(args, name, path)
        if out.is_relative_to(Path(__file__).resolve().parent) or any((p / ".git").exists() for p in out.parents):
            raise HarvestError("choose a private output outside source directories and Git worktrees")
        raw = RECIPE.read_bytes()
        if sha256(raw).hexdigest() != RECIPE_HASH:
            raise HarvestError("pinned kit.json checksum mismatch")
        origin = ({"kind": "casc", **metadata(args.install), "locale_mask": args.locale}
                  if args.install else {"kind": "decoded", "product": None})
        with TemporaryDirectory(prefix=".dsf-harvest-", dir=parent) as stage:
            pack = Path(stage) / "pack"
            pack.mkdir(mode=0o700)
            with reader(args) as read:
                count, missing = build_pack(pack, json.loads(raw), read, origin, fonts_only=args.fonts_only,
                                            allow_missing=args.allow_missing)
            if args.install and metadata(args.install)["build_info_sha256"] != origin["build_info_sha256"]:
                raise HarvestError(".build.info changed during harvest")
            if out.exists() or out.is_symlink():
                raise HarvestError(f"output already exists: {out}")
            pack.rename(out)
        print(f"{out}: {count} files, {missing} missing; see manifest.json")
    except (HarvestError, OSError, ValueError, subprocess.TimeoutExpired) as exc:
        print(f"harvest: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
