from pathlib import Path
from queue import Empty, Full, Queue
from threading import Event, Thread

if __package__:
    from .harvest.pixels import blp
    from .maps._casc import MissingAsset, TerrainError, open_reader
    from .maps.loose_cache import LooseCache, map_cache_root
else:
    from harvest.pixels import blp
    from maps._casc import MissingAsset, TerrainError, open_reader
    from maps.loose_cache import LooseCache, map_cache_root


class IconView:
    def __init__(self, install, publish):
        self.install = install
        self.publish = publish
        self.queue = Queue(maxsize=32)
        self.seen = set()
        self.closed = Event()
        Thread(target=self.run, daemon=True).start()

    def request(self, layers):
        for _, actions in layers:
            for action in actions:
                fid = action.icon
                if type(fid) is not int or not 0 < fid < (1 << 31) or fid in self.seen:
                    continue
                if len(self.seen) >= 512:
                    return
                try:
                    self.queue.put_nowait(fid)
                except Full:
                    return
                self.seen.add(fid)

    def close(self):
        self.closed.set()

    def run(self):
        helper = Path(__file__).with_name("harvest") / "dsf-casc-read"
        cache = map_cache_root()
        loose = LooseCache(self.install, cache)
        try:
            with open_reader(helper, self.install, 2, cache) as read:
                while not self.closed.is_set():
                    try:
                        fid = self.queue.get(timeout=.5)
                    except Empty:
                        continue
                    try:
                        try:
                            source = read(fid)
                        except MissingAsset as exc:
                            if not loose.fetch(exc):
                                continue
                            source = read(fid)
                        icon = blp(source).convert("RGBA").resize((48, 48))
                    except (TerrainError, ValueError, OSError):
                        continue
                    if not self.closed.is_set():
                        self.publish(fid, icon.tobytes())
        except (OSError, TerrainError):
            return
