"""Draw north-up minimap terrain from a user's WoW Forever install."""

from collections import OrderedDict
from contextlib import contextmanager
from dataclasses import dataclass
import json
from math import ceil, floor, isfinite
from pathlib import Path
from struct import Struct

from PIL import Image

if __package__ == "maps":
    from harvest import db2, pixels
else:
    from ..harvest import db2, pixels

from ._casc import MissingAsset, TerrainError, open_reader

__all__ = ["TerrainError", "TerrainFrame", "WorldPoint", "open_terrain"]

ADT_YARDS = 533.33333
TILE_PX = 512
GRID = 64
MAP_DB2 = 1349477
MAP_WDT_FIELD = 21
DEFAULT_HELPER = Path(__file__).resolve().parents[1] / "harvest" / "dsf-casc-read"


@dataclass(frozen=True)
class WorldPoint:
    continent: int
    north: float
    west: float


@dataclass(frozen=True)
class _MapRect:
    continent: int
    top: float
    bottom: float
    left: float
    right: float

    def project(self, x, y):
        return WorldPoint(self.continent, self.top - y * (self.top - self.bottom),
                          self.left - x * (self.left - self.right))


@dataclass(frozen=True)
class TerrainFrame:
    image: Image.Image
    center: WorldPoint
    yards_per_pixel: float

    def pixel(self, point: WorldPoint) -> tuple[float, float] | None:
        """Return north-up frame coordinates, even offscreen, or None for another continent."""
        return _pixel(self.image.size, self.center, self.yards_per_pixel, point)


@dataclass(frozen=True)
class MapTile:
    fid: int
    image: Image.Image
    x: int
    y: int


@dataclass(frozen=True)
class TerrainViewport:
    size: tuple[int, int]
    center: WorldPoint
    yards_per_pixel: float
    crop: tuple[float, float, float, float]
    tiles: tuple[MapTile, ...]

    def pixel(self, point: WorldPoint) -> tuple[float, float] | None:
        return _pixel(self.size, self.center, self.yards_per_pixel, point)


def _pixel(size, center, yards_per_pixel, point):
    if point.continent != center.continent:
        return None
    width, height = size
    return (width / 2 + (center.west - point.west) / yards_per_pixel,
            height / 2 + (center.north - point.north) / yards_per_pixel)


def _load_rects(path):
    if path is None:
        return {}
    try:
        data = json.loads(Path(path).read_text(encoding="utf-8"))
        composites = data.get("assign", {})
        rects = {}
        for key, values in data["rects"].items():
            if key in composites:
                continue
            continent, top, bottom, left, right = values
            if (type(continent) is not int or continent < 0
                    or not all(type(v) in (int, float) and isfinite(v) for v in (top, bottom, left, right))
                    or not (top - bottom > 1 and left - right > 1)):
                raise ValueError(f"invalid world rectangle for UiMap {key}")
            rects[int(key)] = _MapRect(continent, top, bottom, left, right)
        return rects
    except (AttributeError, KeyError, OSError, TypeError, ValueError) as exc:
        raise TerrainError(f"cannot read map rectangles from {path}: {exc}") from exc


def _maid(wdt):
    chunk = Struct("<4sI")
    entry = Struct("<28xI")
    offset = 0
    while offset < len(wdt):
        if offset + chunk.size > len(wdt):
            raise ValueError("truncated WDT chunk header")
        tag, size = chunk.unpack_from(wdt, offset)
        start = offset + chunk.size
        offset = start + size
        if offset > len(wdt):
            raise ValueError("truncated WDT chunk")
        if tag == b"DIAM":
            if size != GRID * GRID * entry.size:
                raise ValueError("invalid WDT MAID size")
            return {(i % GRID, i // GRID): fid for i, (fid,) in
                    enumerate(entry.iter_unpack(memoryview(wdt)[start:offset])) if fid}
    return {}


class Terrain:
    def __init__(self, read, rects):
        self._read = read
        self._rects = rects
        self._wdt_fids = None
        self._tiles_by_continent = {}
        self._images = OrderedDict()

    def project(self, map_id: int, x: float, y: float) -> WorldPoint | None:
        """Convert C_Map normalized coordinates to world yards using the supplied recipe."""
        rect = self._rects.get(map_id)
        if rect is None or not (0 <= x <= 1 and 0 <= y <= 1):
            return None
        return rect.project(x, y)

    def _index(self, continent):
        if self._wdt_fids is None:
            try:
                self._wdt_fids = {rid: fields[MAP_WDT_FIELD] & 0xffffffff
                                  for rid, fields in db2.rows(self._read(MAP_DB2), (MAP_WDT_FIELD,))}
            except (MissingAsset, ValueError) as exc:
                raise TerrainError(f"cannot read Map.db2: {exc}") from exc
        if continent not in self._tiles_by_continent:
            fid = self._wdt_fids.get(continent)
            if not fid:
                return {}
            try:
                self._tiles_by_continent[continent] = _maid(self._read(fid))
            except (MissingAsset, ValueError) as exc:
                raise TerrainError(f"cannot read WDT for continent {continent}: {exc}") from exc
        return self._tiles_by_continent[continent]

    def _tile(self, fid):
        if fid in self._images:
            self._images.move_to_end(fid)
            return self._images[fid]
        try:
            tile = pixels.blp(self._read(fid)).convert("RGB")
        except MissingAsset:
            return None
        except (ValueError, OSError) as exc:
            raise TerrainError(f"cannot decode minimap tile {fid}: {exc}") from exc
        if tile.size != (TILE_PX, TILE_PX):
            tile = tile.resize((TILE_PX, TILE_PX), Image.Resampling.BILINEAR)
        self._images[fid] = tile
        if len(self._images) > 24:
            self._images.popitem(last=False)
        return tile

    def render(self, map_id: int, x: float, y: float, size: tuple[int, int], *,
               yards_across: float = 400) -> TerrainFrame | None:
        """Render around a UiMap coordinate. See render_world for the viewport contract."""
        center = self.project(map_id, x, y)
        if center is None:
            return None
        return self.render_world(center, size, yards_across=yards_across)

    def render_world(self, center: WorldPoint, size: tuple[int, int], *,
                     yards_across: float = 400) -> TerrainFrame | None:
        """Export an RGBA frame. Missing tiles are transparent; no art returns None."""
        viewport = self.viewport(center, size, yards_across=yards_across)
        if viewport is None:
            return None
        _, _, right, bottom = viewport.crop
        canvas = Image.new("RGBA", (ceil(right / TILE_PX) * TILE_PX, ceil(bottom / TILE_PX) * TILE_PX))
        for tile in viewport.tiles:
            canvas.paste(tile.image, (tile.x, tile.y))
        image = canvas.transform(size, Image.Transform.EXTENT, viewport.crop, Image.Resampling.BILINEAR)
        return TerrainFrame(image, center, viewport.yards_per_pixel)

    def viewport(self, center: WorldPoint, size: tuple[int, int], *,
                 yards_across: float = 400) -> TerrainViewport | None:
        """Resolve the decoded tiles and crop for a north-up viewport."""
        width, height = size
        if any(type(n) is not int or not 1 <= n <= 2048 for n in size):
            raise ValueError("viewport dimensions must be integers in 1..2048")
        if not (0 < yards_across <= 4 * ADT_YARDS and yards_across * height / width <= 4 * ADT_YARDS):
            raise ValueError("viewport must cover at most four ADTs along either axis")
        scale = yards_across / width
        col, row = GRID / 2 - center.west / ADT_YARDS, GRID / 2 - center.north / ADT_YARDS
        if not (0 <= col < GRID and 0 <= row < GRID):
            return None
        dx, dy = yards_across / (2 * ADT_YARDS), scale * height / (2 * ADT_YARDS)
        left, top, right, bottom = col - dx, row - dy, col + dx, row + dy
        c0, r0 = floor(left), floor(top)
        c1, r1 = ceil(right), ceil(bottom)
        index = self._index(center.continent)
        tiles = []
        for r in range(max(0, r0), min(GRID, r1)):
            for c in range(max(0, c0), min(GRID, c1)):
                if (fid := index.get((c, r))) is None or (tile := self._tile(fid)) is None:
                    continue
                tiles.append(MapTile(fid, tile, (c - c0) * TILE_PX, (r - r0) * TILE_PX))
        if not tiles:
            return None
        crop = tuple(v * TILE_PX for v in (left - c0, top - r0, right - c0, bottom - r0))
        return TerrainViewport(size, center, scale, crop, tuple(tiles))


@contextmanager
def open_terrain(install, *, recipe=None, helper=DEFAULT_HELPER, locale=0x2, cache=None, fetch_missing=False):
    """Open one worker’s read-only game storage session."""
    from .loose_cache import LooseCache, map_cache_root

    rects = _load_rects(recipe)
    if fetch_missing and cache is None:
        cache = map_cache_root()
    loose = LooseCache(Path(install), Path(cache)) if fetch_missing else None
    with open_reader(helper, install, locale, cache) as read:
        def read_tile(fid):
            try:
                return read(fid)
            except MissingAsset as exc:
                fetched = loose.fetch(exc) if loose else False
                if loose and fid == MAP_DB2 and (sections := loose.map_sections(exc)):
                    return sections
                if fetched:
                    return read(fid)
                raise

        yield Terrain(read_tile, rects)
