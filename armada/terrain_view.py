from dataclasses import dataclass
from pathlib import Path
from threading import Condition, Thread
from time import monotonic

if __package__:
    from .maps import TerrainError, TerrainViewport, WorldPoint, open_terrain
else:
    from maps import TerrainError, TerrainViewport, WorldPoint, open_terrain


@dataclass(frozen=True)
class MapFrame:
    viewport: TerrainViewport
    markers: tuple[tuple[str, float, float], ...]


class TerrainView:
    def __init__(self, game_root, publish):
        self.game_root = game_root
        self.publish = publish
        self.condition = Condition()
        self.request = None
        self.sequence = 0
        self.closed = False
        self.last = None
        self.worker = Thread(target=self.run, daemon=True)
        self.worker.start()

    def request_frame(self, place, width, height):
        if place.indoors or width < 2 or height < 2:
            return
        if place.world is None and (place.map_id is None or place.position is None):
            return
        scale = min(1, 720 / max(width, height))
        size = (max(2, int(width * scale)), max(2, int(height * scale)))
        coords = tuple(round(value, 5) for value in place.position) if place.position else None
        world = (place.world[0], round(place.world[1], 1), round(place.world[2], 1)) if place.world else None
        request = (place.map_id, coords, world, size, place.markers, place.rect)
        with self.condition:
            if request != self.last and not self.closed:
                self.last = request
                self.sequence += 1
                self.request = self.sequence, request
                self.condition.notify()

    def close(self):
        with self.condition:
            self.closed = True
            self.condition.notify()

    def run(self):
        recipe = Path(__file__).with_name("maps") / "worldmap.json"
        reader = terrain = None
        retry = 0.
        try:
            while True:
                with self.condition:
                    self.condition.wait_for(lambda: self.closed or self.request is not None)
                    if self.closed:
                        return
                    sequence, request = self.request
                    self.request = None
                map_id, coords, world, size, markers, rect = request
                result = None
                try:
                    if terrain is None and monotonic() >= retry:
                        reader = open_terrain(self.game_root, recipe=recipe, fetch_missing=True)
                        terrain = reader.__enter__()
                    if terrain:
                        center = WorldPoint(*world) if world else terrain.project(map_id, *coords)
                        frame = terrain.viewport(center, size) if center is not None else None
                        if frame:
                            points = []
                            for kind, x, y in markers:
                                if rect:
                                    continent, top, bottom, left, right = rect
                                    target = WorldPoint(continent, top - y * (top - bottom), left - x * (left - right))
                                else:
                                    target = terrain.project(map_id, x, y)
                                if target and (pixel := frame.pixel(target)):
                                    points.append((kind, *pixel))
                            result = MapFrame(frame, tuple(points))
                except (TerrainError, OSError, ValueError):
                    if terrain and reader:
                        reader.__exit__(None, None, None)
                    terrain = None
                    retry = monotonic() + 15.
                with self.condition:
                    if not self.closed and sequence == self.sequence:
                        self.publish(map_id, result)
        finally:
            if terrain and reader:
                reader.__exit__(None, None, None)
