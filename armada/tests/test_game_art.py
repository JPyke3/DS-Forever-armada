from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Event
from time import monotonic, sleep
import unittest
from unittest.mock import patch

from armada import game_art


class GameArtTest(unittest.TestCase):
    def test_cache_tracks_both_game_build_and_art_recipe(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            build = root / ".build.info"
            recipe = root / "kit.json"
            build.write_bytes(b"game build")
            recipe.write_bytes(b"art recipe")
            with patch.object(game_art, "HARVEST", root), patch.dict(
                    "os.environ", {"XDG_CACHE_HOME": str(root)}, clear=True):
                pack = game_art.art_location(root)
                pack.mkdir(parents=True)
                (pack / "manifest.json").touch()
                self.assertEqual(game_art.cached_art(root), pack)
                recipe.write_bytes(b"new art recipe")
                self.assertIsNone(game_art.cached_art(root))
                recipe.write_bytes(b"art recipe")
                self.assertEqual(game_art.cached_art(root), pack)
                build.write_bytes(b"new game build")
                self.assertIsNone(game_art.cached_art(root))

    def test_cancelled_harvest_discards_partial_output(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            (root / ".build.info").touch()
            (root / "kit.json").touch()
            (root / "dsf-casc-read").touch()
            (root / "harvest.py").write_text(
                "from pathlib import Path\n"
                "from sys import argv\n"
                "from time import sleep\n"
                "out = Path(argv[argv.index('--out') + 1])\n"
                "out.mkdir()\n"
                "(out / 'partial.png').touch()\n"
                "Path(argv[argv.index('--install') + 1], 'started').touch()\n"
                "sleep(30)\n",
            )
            cancelled = Event()
            with (patch.object(game_art, "HARVEST", root),
                  patch.dict("os.environ", {"XDG_CACHE_HOME": str(root)}, clear=True),
                  ThreadPoolExecutor(max_workers=1) as runner):
                art = runner.submit(game_art.prepare_art, root, cancelled.is_set)
                try:
                    until = monotonic() + 3
                    while not (root / "started").exists() and not art.done() and monotonic() < until:
                        sleep(.01)
                    self.assertTrue((root / "started").is_file())
                finally:
                    cancelled.set()
                with self.assertRaises(InterruptedError):
                    art.result(3)
                self.assertEqual(list(game_art.cache_root().iterdir()), [])
