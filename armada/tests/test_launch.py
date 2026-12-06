import os
import socket
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from gaming_mode import bottom_display, bottom_environment, pause_bottom_shell
from launch import Game, Runtime, Settings, game_at, launch_spec, runtime_at


class LauncherTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)

    def test_only_windows_forever_install_is_selected(self):
        game = self.root / "WoW Forever"
        (game / "Data").mkdir(parents=True)
        flavor = game / "_forever_"
        flavor.mkdir()
        (game / ".build.info").write_text("Active!DEC:1|Product!STRING:0\n1|wow\n0|wowf\n")
        (flavor / "Wow.exe").touch()
        self.assertIsNone(game_at(game))
        (flavor / "WOW-ARM64.EXE").touch()
        self.assertEqual(game_at(game).executable, flavor / "WOW-ARM64.EXE")

    def test_armada_proton_and_private_prefix(self):
        steam = self.root / ".local/share/Steam"
        steam.mkdir(parents=True)
        tools = self.root / "system-tools"
        proton = tools / "proton-cachyos-test-arm64/proton"
        proton.parent.mkdir(parents=True)
        proton.touch()
        proton.chmod(0o755)
        (self.root / "Data").mkdir()
        (self.root / ".build.info").write_text("Product!STRING:0\nwow_classic_beta\n")
        flavor = self.root / "_classic_beta_"
        flavor.mkdir()
        (flavor / "WowB-ARM64.exe").touch()
        prefix = self.root / "DS Forever prefix"
        with patch.dict(os.environ, {"SteamAppId": "480"}, clear=True):
            command, env = launch_spec(runtime_at(self.root, tools), game_at(self.root), prefix)
        self.assertEqual(command, [str(proton), "waitforexitandrun", str(flavor / "WowB-ARM64.exe"), "-d3d11"])
        self.assertEqual(env["STEAM_COMPAT_DATA_PATH"], str(prefix))
        self.assertEqual(env["STEAM_COMPAT_CLIENT_INSTALL_PATH"], str(steam))
        self.assertEqual(env["STEAM_COMPAT_INSTALL_PATH"], str(self.root))
        self.assertEqual(env["SteamAppId"], "0")
        self.assertEqual(env["SteamGameId"], "0")
        self.assertTrue(prefix.is_dir())

    def test_only_app_injected_turnip_flags_stay_out_of_game_environment(self):
        game = Game(self.root, "wowf", self.root / "_forever_/Wow-ARM64.exe")
        runtime = Runtime(self.root / "Steam", self.root / "proton")
        for inherited, expected in (
            ({"TU_DEBUG": "flushall", "DSF_GTK_TU_DEBUG": "flushall"}, None),
            ({"TU_DEBUG": "flushall"}, "flushall"),
            ({"TU_DEBUG": ""}, ""),
            ({"TU_DEBUG": "syncdraw", "DSF_GTK_TU_DEBUG": "flushall"}, "syncdraw"),
        ):
            with self.subTest(inherited=inherited), patch.dict(os.environ, inherited, clear=True):
                _, env = launch_spec(runtime, game, self.root / "prefix")
                self.assertEqual(env.get("TU_DEBUG"), expected)
                self.assertNotIn("DSF_GTK_TU_DEBUG", env)
                self.assertEqual(os.environ["TU_DEBUG"], inherited["TU_DEBUG"])

    def test_steam_shortcut_keeps_its_identity_and_private_prefix(self):
        root = self.root / "WoW Forever"
        game = Game(root, "wowf", root / "_forever_/Wow-ARM64.exe")
        runtime = Runtime(self.root / "Steam", self.root / "proton")
        prefix = self.root / "DS Forever prefix"
        inherited = {
            "SteamAppId": "2916748573",
            "SteamGameId": "12527339731723223040",
            "SDL_GAMECONTROLLERCONFIG": "steam-input-mapping",
            "LD_PRELOAD": "/steam/gameoverlayrenderer.so",
        }
        with patch.dict(os.environ, {**inherited, "STEAM_COMPAT_DATA_PATH": "/steam/compatdata"}, clear=True):
            _, env = launch_spec(runtime, game, prefix)
        self.assertEqual({key: env[key] for key in inherited}, inherited)
        self.assertEqual(env["STEAM_COMPAT_DATA_PATH"], str(prefix))

    def test_armada_bottom_display_requires_a_live_gamescope_socket(self):
        secondary = self.root / "gamescope-secondary"
        env = {"XDG_RUNTIME_DIR": str(self.root), "GAMESCOPE_WAYLAND_DISPLAY": "gamescope-0"}
        with patch("gaming_mode.PLASMA_SESSION", Path(__file__)), socket.socket(socket.AF_UNIX) as server:
            secondary.touch()
            self.assertIsNone(bottom_display(env))
            secondary.unlink()
            server.bind(str(secondary))
            self.assertEqual(bottom_display(env), secondary)
            self.assertIsNone(bottom_display({"XDG_RUNTIME_DIR": str(self.root)}))

    def test_steam_overlay_is_reserved_for_the_game_on_the_upper_display(self):
        env = {"LD_PRELOAD": "/usr/lib/libXrandr.so.2:/steam/gameoverlayrenderer.so",
               "WAYLAND_SOCKET": "9", "SteamOverlayGameId": "123", "SteamGameId": "123"}
        secondary = self.root / "gamescope-secondary"
        companion = bottom_environment(env, secondary)
        self.assertEqual(companion["WAYLAND_DISPLAY"], str(secondary))
        self.assertEqual(companion["LD_PRELOAD"], "/usr/lib/libXrandr.so.2")
        self.assertEqual(companion["SteamGameId"], "123")
        self.assertNotIn("SteamOverlayGameId", companion)
        self.assertNotIn("WAYLAND_SOCKET", companion)
        self.assertEqual(env["SteamOverlayGameId"], "123")

    def test_setup_owns_shell_restore_across_companion_handoff(self):
        with (
            patch("gaming_mode.subprocess.check_output", side_effect=["activating\n", "inactive\n"]),
            patch("gaming_mode.subprocess.run") as command,
        ):
            command.return_value.returncode = 0
            pause_bottom_shell()
            pause_bottom_shell()

        commands = [call.args[0] for call in command.call_args_list]
        self.assertEqual(len(commands), 3)
        self.assertEqual(commands[1][0], "systemd-run")
        self.assertEqual(commands[1][-2:], ["--restore-bottom", str(os.getpid())])
        self.assertEqual(commands[2], ["systemctl", "--user", "stop", "armada-bottom-screen.service"])

    def test_steam_experimental_uses_the_arm64_runtime(self):
        steam = self.root / ".local/share/Steam"
        common = steam / "steamapps/common"
        proton = common / "Proton Experimental (ARM64)/proton"
        runtime = common / "SteamLinuxRuntime_4-arm64/run"
        for path in (proton, runtime):
            path.parent.mkdir(parents=True)
            path.touch()
            path.chmod(0o755)
        (self.root / "Data").mkdir()
        (self.root / ".build.info").write_text("Product!STRING:0\nwowf\n")
        exe = self.root / "_forever_/Wow-ARM64.exe"
        exe.parent.mkdir()
        exe.touch()
        with patch.dict(os.environ, {}, clear=True):
            command, env = launch_spec(runtime_at(self.root, self.root / "no-system-tools"), game_at(self.root), self.root / "prefix")
        self.assertEqual(command, [str(runtime), "--", str(proton), "waitforexitandrun", str(exe), "-d3d11"])
        self.assertEqual(env["STEAM_COMPAT_TOOL_PATHS"], f"{proton.parent}:{runtime.parent}")

    def test_installed_wow_compatibility_tool_takes_precedence(self):
        steam = self.root / ".local/share/Steam"
        common = steam / "steamapps/common"
        experimental = common / "Proton Experimental (ARM64)/proton"
        container = common / "SteamLinuxRuntime_4-arm64/run"
        patched = steam / "compatibilitytools.d/proton-11.0-2e-arm64-fix/proton"
        for path in (experimental, container, patched):
            path.parent.mkdir(parents=True)
            path.touch()
            path.chmod(0o755)

        with patch.dict(os.environ, {}, clear=True):
            self.assertEqual(runtime_at(self.root), Runtime(steam, patched, container))
        with patch.dict(os.environ, {"DSF_PROTON": str(experimental.parent)}, clear=True):
            self.assertEqual(runtime_at(self.root), Runtime(steam, experimental, container))

    def test_settings_survive_image_replacement(self):
        path = self.root / "settings.json"
        self.assertIsNone(Settings.read(path))
        settings = Settings(self.root / "WoW Forever", "eu", smart_graphics=True)
        settings.write(path)
        self.assertEqual(Settings.read(path), settings)
        path.write_text('{"game_root": "/game", "region": "eu", "polestar": true}')
        self.assertEqual(Settings.read(path), Settings(Path("/game"), "eu", polestar=True))
        path.write_text("{invalid JSON}")
        self.assertIsNone(Settings.read(path))


if __name__ == "__main__":
    unittest.main()
