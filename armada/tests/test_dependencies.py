from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
from zipfile import ZipFile

from armada.dependencies import QUESTIEDB, SMART_GRAPHICS, install_dependencies


class DependencyTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.flavor = Path(temp.name)
        self.addons = self.flavor / "Interface/AddOns"
        self.addons.mkdir(parents=True)

    @staticmethod
    def archive(destination, extra=None, floor=1):
        with ZipFile(destination, "w") as archive:
            archive.writestr("QuestieDB/QuestieDB_Forever.toc", "## Version: 1.1.10\n")
            archive.writestr("QuestieDB/src/config.lua", f"config.minSupportedContract = {floor}\nconfig.contractVersion = 5\n")
            if extra:
                archive.writestr(extra, "unexpected data")

    def test_installs_dependency_once_without_overwriting_any_addon(self):
        other = self.addons / "Unrelated.toc"
        other.write_text("User data")
        with patch("armada.dependencies.download", side_effect=lambda addon, path: self.archive(path)) as download:
            install_dependencies(self.flavor, False, lambda _: None)
            install_dependencies(self.flavor, False, lambda _: None)
        self.assertEqual(download.call_count, 1)
        self.assertEqual(download.call_args.args[0], QUESTIEDB)
        self.assertTrue((self.addons / "QuestieDB/QuestieDB_Forever.toc").is_file())
        self.assertEqual(other.read_text(), "User data")

    def test_archive_traversal_or_incompatible_contract_leaves_no_install(self):
        for extra, floor in (("QuestieDB/../../escape", 1), (None, 2)):
            with self.subTest(extra=extra, floor=floor):
                with patch("armada.dependencies.download", side_effect=lambda addon, path: self.archive(path, extra, floor)):
                    with self.assertRaises(ValueError):
                        install_dependencies(self.flavor, False, lambda _: None)
                self.assertEqual(list(self.addons.iterdir()), [])

    def test_smart_graphics_is_opt_in_and_preserves_existing_install(self):
        def fixture(addon, path):
            if addon == QUESTIEDB:
                self.archive(path)
            else:
                with ZipFile(path, "w") as archive:
                    archive.writestr("ForeverSmartGraphics/ForeverSmartGraphics.toc", "## Version: 1.1.0\n")
                    archive.writestr("ForeverSmartGraphics/LICENSE", "MIT")

        with patch("armada.dependencies.download", side_effect=fixture) as download:
            install_dependencies(self.flavor, False, lambda _: None)
            self.assertFalse((self.addons / "ForeverSmartGraphics").exists())
            install_dependencies(self.flavor, False, lambda _: None, smart_graphics=True)
            self.assertEqual([call.args[0] for call in download.call_args_list], [QUESTIEDB, SMART_GRAPHICS])
            marker = self.addons / "ForeverSmartGraphics/ForeverSmartGraphics.toc"
            marker.write_text("## Version: user copy\n")
            install_dependencies(self.flavor, False, lambda _: None, smart_graphics=True)
            self.assertEqual(download.call_count, 2)
        self.assertEqual(marker.read_text(), "## Version: user copy\n")
        self.assertEqual(marker.with_name("LICENSE").read_text(), "MIT")

    def test_one_addon_download_failure_does_not_prevent_the_others(self):
        def fixture(addon, path):
            if addon == QUESTIEDB:
                raise OSError("publisher unreachable")
            with ZipFile(path, "w") as archive:
                archive.writestr("ForeverSmartGraphics/ForeverSmartGraphics.toc", "## Version: 1.1.0\n")

        with patch("armada.dependencies.download", side_effect=fixture):
            with self.assertRaises(OSError):
                install_dependencies(self.flavor, False, lambda _: None, smart_graphics=True)
        self.assertTrue((self.addons / "ForeverSmartGraphics/ForeverSmartGraphics.toc").is_file())


if __name__ == "__main__":
    unittest.main()
