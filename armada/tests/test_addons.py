import hashlib
import os
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from armada.addons import prepare


UPSTREAM = (
    Path(__file__).resolve().parents[1] / "assets"
)


class PrepareTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.flavor = self.root / "_forever_"
        self.addons = self.flavor / "Interface/AddOns"
        self.config = self.flavor / "WTF/Config.wtf"
        self.assets = self.root / "companion"

    def bundle(self, files):
        lines = ["set 455"]
        for name, data in files.items():
            self.write(self.assets / "addons" / name, data)
            digest = hashlib.md5(data, usedforsecurity=False).hexdigest()
            lines.append(f"{digest}  {name}")
        self.write(self.assets / "manifest.txt", ("\n".join(lines) + "\n").encode())

    @staticmethod
    def write(path, data):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)

    @staticmethod
    def mark(path):
        os.utime(path, ns=(1_000_000_000, 1_000_000_000))
        return PrepareTests.identity(path)

    @staticmethod
    def identity(path):
        info = path.stat()
        return info.st_ino, info.st_mtime_ns

    def test_installs_real_upstream_bundle_in_either_flavor(self):
        entries = (UPSTREAM / "manifest.txt").read_text(encoding="ascii").splitlines()[1:]
        wanted = {line.split("  ", 1)[1] for line in entries if line}
        self.assertIn("WowCompanion/Sink.lua", wanted)
        for name in ("_forever_", "_classic_beta_"):
            with self.subTest(flavor=name):
                flavor = self.root / name
                self.assertIsNone(prepare(flavor, UPSTREAM))
                addons = flavor / "Interface/AddOns"
                installed = {
                    path.relative_to(addons).as_posix() for path in addons.rglob("*")
                    if path.is_file()
                }
                self.assertEqual(installed, wanted)
                for rel in wanted:
                    self.assertEqual((addons / rel).read_bytes(),
                                     (UPSTREAM / "addons" / rel).read_bytes(), rel)
                self.assertEqual((flavor / "WTF/Config.wtf").read_bytes(),
                                 b'SET developerLog "1"\n')

    def test_client_defaults_complete_first_run_without_overwriting_choices(self):
        self.bundle({"WowCompanion/WowCompanion.toc": b"addon"})
        self.write(self.config, b'SET audioLocale "enGB"\r\nSET gxApi "D3D12"\r\n')
        prepare(self.flavor, self.assets, product="wowf", region="eu")
        self.assertEqual((self.flavor / ".flavor.info").read_text(), "Product Flavor!STRING:0\nwowf\n")
        config = self.config.read_bytes()
        for line in (b'SET textLocale "enUS"', b'SET audioLocale "enGB"', b'SET gxApi "D3D12"',
                     b'SET agentUID "wowf"', b'SET portal "eu"', b'SET GamePadEnable "1"',
                     b'SET gxWindowedResolution "1920x1080"', b'SET InputDeviceInterfaceStyle "1"',
                     b'SET GamepadDisableTooltips "1"', b'SET GamePadTurnWithCamera "1"',
                     b'SET useUiScale "1"', b'SET uiScale "1"'):
            self.assertIn(line + b"\r\n", config)
        self.assertEqual(config.count(b"audioLocale"), 1)
        prepare(self.flavor, self.assets, product="wowf", region="eu")
        self.assertEqual(self.config.read_bytes(), config)

    def test_launch_reenables_controller_mode_without_changing_player_scale_or_modifiers(self):
        self.bundle({"WowCompanion/WowCompanion.toc": b"addon"})
        settings = (b'SET useUiScale "0"\r\nSET uiScale "0.85"\r\n'
                    b'SET gxWindowedResolution "1440x810"\r\n'
                    b'SET GamePadEmulateCtrl "PADLSHOULDER"\r\n'
                    b'SET GamePadTurnWithCamera "0"\r\n'
                    b'SET GamepadDisableTooltips "0"\r\n')
        self.write(self.config, b'\xef\xbb\xbfSeT\tGAMEPADENABLE "0"\r\n'
                                b'SET InputDeviceInterfaceStyle "2"\r\n' + settings +
                                b'SET GamePadEnable "0"')
        prepare(self.flavor, self.assets, product="wowf")
        config = self.config.read_bytes()
        self.assertTrue(config.startswith(b'\xef\xbb\xbfSeT\tGAMEPADENABLE "1"\r\n'
                                          b'SET InputDeviceInterfaceStyle "1"\r\n' + settings +
                                          b'SET GamePadEnable "1"\r\n'))
        self.assertEqual(config.count(b'SET GamePadTurnWithCamera '), 1)
        self.assertEqual(config.count(b'SET GamepadDisableTooltips '), 1)
        prepare(self.flavor, self.assets, product="wowf")
        self.assertEqual(self.config.read_bytes(), config)

    def test_one_scale_line_is_enough_to_keep_the_players_choice(self):
        self.bundle({"WowCompanion/WowCompanion.toc": b"addon"})
        for setting in (b'\xef\xbb\xbfSeT\tUSEUISCALE "0"', b'SET UISCALE "0.85"'):
            with self.subTest(setting=setting):
                self.write(self.config, setting)
                prepare(self.flavor, self.assets, product="wowf")
                scale_lines = [line for line in self.config.read_bytes().splitlines()
                               if b"uiscale" in line.lower()]
                self.assertEqual(scale_lines, [setting])

    def test_relaunch_changes_only_differing_listed_files(self):
        toc = "WowCompanion/WowCompanion.toc"
        media = "WowCompanion/Media/icon.tga"
        self.bundle({toc: b"old\r\n", media: b"\x00\xff"})
        self.write(self.assets / "addons/WowCompanion/Unlisted.lua", b"not bundled")
        preserved = {
            self.addons / "OtherAddon/OtherAddon.toc": b"other addon",
            self.addons / "WowCompanionExtra/Extra.lua": b"similar name",
            self.addons / "WowCompanion/UserFile.lua": b"unlisted installed file",
            self.flavor / "WTF/Account/A/Realm/Name/AddOns.txt": b"OtherAddon: disabled\r\n",
        }
        for path, data in preserved.items():
            self.write(path, data)
        prepare(self.flavor, self.assets)
        self.assertFalse((self.addons / "WowCompanion/Unlisted.lua").exists())
        self.assertEqual((self.addons / toc).read_bytes(), b"old\r\n")

        marked = {path: self.mark(path) for path in (*preserved, self.addons / media, self.config)}
        self.bundle({toc: b"new\r\n", media: b"\x00\xff"})
        prepare(self.flavor, self.assets)
        self.assertEqual((self.addons / toc).read_bytes(), b"new\r\n")
        self.assertEqual((self.addons / media).read_bytes(), b"\x00\xff")
        for path, data in preserved.items():
            self.assertEqual(path.read_bytes(), data)
        self.assertEqual({path: self.identity(path) for path in marked}, marked)

        marked[self.addons / toc] = self.mark(self.addons / toc)
        prepare(self.flavor, self.assets)
        self.assertEqual({path: self.identity(path) for path in marked}, marked)

    def test_changes_only_developer_log_values(self):
        self.bundle({"WowCompanion/WowCompanion.toc": b"addon"})
        original = (b'\xef\xbb\xbf  SeT\tDEVELOPERLOG "0"\t\r\n'
                    b'SET InputDeviceInterfaceStyle "0"\r\n'
                    b'SET advancedCombatLogging "1"\r\n'
                    b'# SET developerLog "0"\r\n'
                    b'SET gxApi "D3D12"\r\n'
                    b'SET realmName "\xff"\r\n'
                    b'SET developerLog "0"')
        self.write(self.config, original)
        self.config.chmod(0o640)
        prepare(self.flavor, self.assets)
        expected = (original.replace(b'DEVELOPERLOG "0"', b'DEVELOPERLOG "1"')
                    .removesuffix(b'SET developerLog "0"') + b'SET developerLog "1"')
        self.assertEqual(self.config.read_bytes(), expected)
        self.assertEqual(self.config.stat().st_mode & 0o777, 0o640)

    def test_launch_reenables_bundled_addons_at_account_and_character_scope(self):
        self.bundle({"WowCompanion/WowCompanion.toc": b"core",
                     "WowCompanionHub/WowCompanionHub.toc": b"hub"})
        account = self.flavor / "WTF/Account/A"
        wide = account / "AddOns.txt"
        character = account / "Realm/Name/AddOns.txt"
        outside = self.root / "Other/AddOns.txt"
        for path, data in (
            (wide, b"\xef\xbb\xbfWowCompanion : disabled  \r\nOtherAddon: disabled\r\n"),
            (character, b"WowCompanionHub: disabled\nWowCompanionExtra: disabled"),
            (outside, b"WowCompanion: disabled\n"),
        ):
            self.write(path, data)
        (account / "Realm/Linked").symlink_to(outside.parent, target_is_directory=True)
        wide.chmod(0o640)

        prepare(self.flavor, self.assets)
        self.assertEqual(wide.read_bytes(), b"\xef\xbb\xbfWowCompanion : enabled  \r\nOtherAddon: disabled\r\n")
        self.assertEqual(character.read_bytes(), b"WowCompanionHub: enabled\nWowCompanionExtra: disabled")
        self.assertEqual(outside.read_bytes(), b"WowCompanion: disabled\n")
        self.assertEqual(wide.stat().st_mode & 0o777, 0o640)
        marked = {path: self.mark(path) for path in (wide, character, outside)}
        prepare(self.flavor, self.assets)
        self.assertEqual({path: self.identity(path) for path in marked}, marked)

    def test_appends_setting_with_existing_line_endings(self):
        self.bundle({"WowCompanion/WowCompanion.toc": b"addon"})
        for existing, suffix in (
            (b'SET gxApi "D3D12"\r\nSET maxFPS "45"', b'\r\nSET developerLog "1"\r\n'),
            (b'SET gxApi "D3D12"', b'\nSET developerLog "1"\n'),
            (b'\xef\xbb\xbf', b'SET developerLog "1"\n'),
        ):
            with self.subTest(config=existing):
                self.write(self.config, existing)
                prepare(self.flavor, self.assets)
                self.assertEqual(self.config.read_bytes(), existing + suffix)

    def test_rejects_damaged_bundle_before_changing_installation(self):
        toc = "WowCompanion/WowCompanion.toc"
        other = "WowCompanion/Sink.lua"
        self.bundle({toc: b"new", other: b"expected"})
        self.write(self.assets / "addons" / other, b"damaged")
        self.write(self.addons / toc, b"old")
        self.write(self.config, b'SET developerLog "0"\n')
        with self.assertRaises(ValueError):
            prepare(self.flavor, self.assets)
        self.assertEqual((self.addons / toc).read_bytes(), b"old")
        self.assertEqual(self.config.read_bytes(), b'SET developerLog "0"\n')

    def test_rejects_manifest_paths_outside_addons(self):
        for name in ("WowCompanion/../../victim", "/tmp/victim", r"WowCompanion\victim"):
            with self.subTest(name=name):
                self.bundle({"WowCompanion/WowCompanion.toc": b"addon"})
                manifest = self.assets / "manifest.txt"
                with manifest.open("a", encoding="ascii") as file:
                    file.write(f"{'0' * 32}  {name}\n")
                with self.assertRaises(ValueError):
                    prepare(self.flavor, self.assets)
                self.assertFalse(self.flavor.exists())

    def test_does_not_follow_addon_directory_symlink(self):
        self.bundle({"WowCompanion/Sink.lua": b"bundle"})
        target = self.addons / "OtherAddon/Sink.lua"
        self.write(target, b"user addon")
        link = self.addons / "WowCompanion"
        link.symlink_to(target.parent, target_is_directory=True)
        with self.assertRaises(OSError):
            prepare(self.flavor, self.assets)
        self.assertTrue(link.is_symlink())
        self.assertEqual(target.read_bytes(), b"user addon")
        self.assertFalse(self.config.exists())

    def test_does_not_follow_config_symlink(self):
        self.bundle({"WowCompanion/Sink.lua": b"bundle"})
        target = self.root / "user.wtf"
        self.write(target, b'SET developerLog "0"\n')
        self.config.parent.mkdir(parents=True)
        self.config.symlink_to(target)
        with self.assertRaises(OSError):
            prepare(self.flavor, self.assets)
        self.assertTrue(self.config.is_symlink())
        self.assertEqual(target.read_bytes(), b'SET developerLog "0"\n')
        self.assertFalse(self.addons.exists())


if __name__ == "__main__":
    unittest.main()
