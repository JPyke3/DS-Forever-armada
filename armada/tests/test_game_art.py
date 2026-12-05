from pathlib import Path
from tempfile import TemporaryDirectory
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
