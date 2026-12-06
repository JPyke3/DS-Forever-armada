# Play on the Thor displays

The launcher starts the game through ARM64 Proton. With one display, a Desktop Mode launch keeps the companion windowed. Steam opens only the game when it exposes one display and Armada's Gamescope secondary socket is unavailable. In Thor Gaming Mode, that socket gives the launcher and companion a lower display.

## Sub-features

- `play-appimage` starts the selected ARM64 client and prepares the add-ons.
- `play-displays` places setup and play windows and switches the companion display.
- `play-exit` closes the launcher-owned companion after WoW exits.
- `play-steam` launches from the Steam shortcut and uses the displays that Steam exposes.

## How to get to it (user POV)

- Open the executable AppImage in Thor Desktop Mode. Choose a game folder on first launch. Once the checks finish, select **Play**. Use **Battle.net login** to change sign-in before playing.
- Add the AppImage as a non-Steam game, then open it from Gaming Mode. Follow the [Steam shortcut setup](../../../../README.md#play-from-steam-gaming-mode).
- Open **Menu** before entering the world or **Settings** in-world. Use **Companion display** to pick **Upper display**, **Lower display**, or **Windowed** when a second monitor is present.
- Start just the companion with `--companion-only GAME_FLAVOR --display lower`, `--display upper`, or `--display windowed`.

## Driving it with the AppImage and Thor displays

- **Prepare.** On AArch64, build the [AppImage](../../../../README.md#build-the-appimage). Set up the [tested runtime and driver](../../../../docs/ui-parity.md#current-thor-checkpoint) on Thor. Use a disposable game copy and fresh absolute XDG data, configuration, and state directories.
- **Launch.** Open the selected AppImage with `--choose` in Desktop Mode. Select the folder containing `.build.info`, and start the game. Check for the WoW sign-in form, the companion, `_forever_/Interface/AddOns/WowCompanion`, and the launcher's `session.log`. After world entry with the account owner, confirm the game writes WCB1 records under `_forever_/Logs/General.log`.
- **Place.** Capture both physical displays during first-run setup, Ready, Battle.net entry, launch progress, and world entry. Check that the lower display shows the checks and that its **Battle.net login** shortcut opens the form on the upper display. While that form is open, the lower surface keeps the checklist, shows **Enter your Battle.net login on the upper screen.**, and hides the touch shortcuts. From Ready, use the lower **Play** shortcut. Open **Settings** and exercise each offered display option. Check the destination on X11. In Wayland Desktop Mode, the companion requests fullscreen on the current output. Repeat with one display and check the windowed fallback. On one display the pause wheel's display control reads **Display switch unavailable**.
- **Steam.** Launch the shortcut in Thor Gaming Mode. Confirm the shortcut stops at Ready and opens **Menu** before play. Check WoW on the upper display and the companion on the Gamescope lower socket. Check that the lower-screen shell stays closed through the handoff. On a one-display Steam session without the secondary socket, check that only WoW starts. Verify Steam Input and the overlay using the configured controller layout.
- **Exit.** Exit the game through WoW. Observe the launcher-owned companion close. In Gaming Mode, check that the lower-screen shell returns when the launcher exits. A normal Desktop Mode launch returns to setup with **Play** and the stored game root and region. Stop a separately launched companion through **Close companion**.
- **Recover.** If the lower launcher surface closes, check that setup and Play still work on the upper display. For a game start failure, check that the upper display shows the error and the lower display offers **Try again** when available.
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

Check that **Waiting for the world.** appears in a window and **Menu** has no display dropdown. Choose **Close companion** and check that the command exits successfully.

## Gotchas

- Fullscreen placement, graphics, Steam Input, touch delivery, and Android parity require the physical setup.
- The patched Proton, graphics libraries, and Turnip driver are external to the AppImage. Record the versions and any manual setup when reporting the launch.
- Dismiss only the game and the companion from your verification run. Keep other sessions and the player's original game files separate.
