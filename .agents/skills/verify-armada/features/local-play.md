# Play on Odin and Thor

The launcher starts the game through ARM64 Proton. With one display, verify that Play starts WoW with third-party add-ons available and the companion off. Enable **Settings → Experimental → Respec enhancements** to test the companion. Desktop Mode keeps it windowed. With one Steam display and no Gamescope secondary socket, the companion shares the game display through X11 or XWayland. In Thor Gaming Mode, that socket gives the launcher and companion a lower display.

## Sub-features

- `play-appimage` starts the selected ARM64 client and restores or parks managed add-ons.
- `play-displays` places setup and play windows and switches the companion display.
- `play-exit` closes the launcher-owned companion after WoW exits.
- `play-steam` launches from the Steam shortcut and uses the displays that Steam exposes.

## How to get to it (user POV)

- Open the executable AppImage in Thor Desktop Mode. Choose a game folder on first launch. Once the checks finish, select **Play**. Use **Battle.net login** to change sign-in before playing.
- Add the AppImage as a non-Steam game, then open it from Gaming Mode. Follow the [Steam shortcut setup](../../../../docs/guide.md#play-from-steam-gaming-mode).
- Open **Settings** in the world. Under **Look**, **Companion display** lets you pick **Upper**, **Lower**, or **Windowed** when a second monitor is present (on one monitor it stays **Windowed** and shows **Connect a second display to change placement.**).
- Start just the companion with `--companion-only GAME_FLAVOR --display lower`, `--display upper`, `--display windowed`, or `--display single` on X11.

## Display sizes and dual-screen variants

| Variant | Upper display | Lower display | Notes |
| --- | --- | --- | --- |
| Thor Gaming Mode (Steam) | `1920x1080` (`16:9`, WoW / launcher) | `1240x1080` (`31:27`, `gamescope-secondary`) | Dim logo during setup and login, then `--display gaming-mode` fullscreen |
| Dual-monitor Desktop Mode | `1920x1080` (`16:9`, WoW / launcher) | `1240x1080` (`31:27`, or second monitor) | X11 `desktop_split` lower logo, then **Upper** / **Lower** / **Windowed** placement |
| Steam single display, enhancements on | `1920x1080` (WoW with companion overlay) | None | `--display single` waits for world entry and leaves uncovered space to WoW |
| Desktop single display, enhancements on | `1920x1080` (`16:9`, launcher / WoW) | `760x662` (`31:27`, windowed companion) | Single-screen setup; **Companion display** notes a second display is required |

## Driving it with the AppImage and Thor displays

- **Prepare.** On AArch64, build the [AppImage](../../../../docs/guide.md#build-the-appimage). Set up the [tested runtime and driver](../../../../docs/ui-parity.md#current-thor-checkpoint) on Thor. Use a disposable game copy and fresh absolute XDG data, configuration, and state directories.
- **Launch.** Open the selected AppImage with `--choose` in Desktop Mode. Select the folder containing `.build.info`, and start the game. Check for the WoW sign-in form, the companion, `_forever_/Interface/AddOns/WowCompanion`, and the launcher's `session.log`. After world entry with the account owner, confirm the game writes WCB1 records under `_forever_/Logs/General.log`.
- **Place.** Capture both physical displays during first-run setup, Ready, Battle.net entry, launch progress, and world entry. Use the upper display for login and Play. The lower display should show a dim logo from setup through character selection, then switch to the dashboard. Open **Settings** and exercise each offered display option. Check the destination on X11. In Wayland Desktop Mode, the companion requests fullscreen on the current output. Repeat with one display and experimental enhancements on to check the windowed fallback. On one display the pause wheel's display control reads **Display switch unavailable**.
- **Steam.** Launch the shortcut in Thor Gaming Mode. Confirm the shortcut opens **Game** with **Play** selected. Check WoW on the upper display (`1920x1080`) and the companion on the Gamescope lower socket (`1240x1080`). Check that the lower-screen shell stays closed through the handoff. On a one-display Steam session without the secondary socket, first verify that no companion process starts and only the bundled companion folders move out of AddOns. Check that Polestar remains active and that Play restores previously parked third-party packages. Quit the game, enable enhancements and play again. Check that the game retains keyboard focus. Enter the world, then open **Chat** and **Type**. Check that **Back** closes the keyboard before Chat. Open **Quests**, switch to **Map** and use **Y** to expand it. Press Right and **A** to inspect an aura, then back out and use Down and **A** for mail. Open **Bags** and inspect a slot. Verify that party markers hide only where covered, the game still draws names and bars, and a hold opens the correct member's focus menu. Check that clicks outside the docks reach the game and logging out clears all docks. Verify Steam Input and the overlay using the configured controller layout.
- **Exit.** Exit the game through WoW. Observe the launcher-owned companion close. In Gaming Mode, check that the lower-screen shell returns when the launcher exits. A normal Desktop Mode launch returns to setup with **Play** and the stored game root and region. Stop a separately launched companion through **Close companion**.
- **Recover.** If the lower launcher surface closes, check that setup and Play still work on the upper display. For a game start failure, check that the upper display shows the error and offers **Try again** when available.
- **Compare.** For release parity, collect the matching Android and Armada `top.png` and `bottom.png` pairs described in the [parity gate](../../../../docs/ui-parity.md#visual-reference) and run `armada/compare-screens.sh` on the pair of capture directories.

## Check the AppImage on one display

On an AArch64 desktop with one display, run the built AppImage with an empty game log directory and a disposable profile. Set `appimage` to the absolute path to the AppImage.

```bash
(
    set -e
    scratch=$(mktemp -d)
    trap 'rm -rf -- "$scratch"' EXIT
    mkdir -p "$scratch/_forever_/Logs"
    XDG_DATA_HOME="$scratch/data" XDG_CONFIG_HOME="$scratch/config" \
        XDG_STATE_HOME="$scratch/state" XDG_CACHE_HOME="$scratch/cache" \
        APPIMAGE_EXTRACT_AND_RUN=1 "$appimage" \
        --companion-only "$scratch/_forever_" --display lower
)
```

Check that the dim logo appears in a window. Close the window and check that the command exits successfully.

## Gotchas

- Fullscreen placement, graphics, Steam Input, touch delivery, and Android parity require the physical setup.
- The patched Proton, graphics libraries, and Turnip driver are external to the AppImage. Record the versions and any manual setup when reporting the launch.
- Dismiss only the game and the companion from your verification run. Keep other sessions and the player's original game files separate.
