# Play on the Thor displays

The launcher starts the game through ARM64 Proton and places the companion on the other display. With one display, a Desktop Mode launch keeps the companion windowed. A Steam shortcut with one display opens only the game.

## Sub-features

- `play-appimage` starts the selected ARM64 client and prepares the add-ons.
- `play-displays` places setup and play windows and switches the companion display.
- `play-exit` closes the launcher-owned companion after WoW exits.
- `play-steam` launches from the Steam shortcut and uses the displays that Steam exposes.

## How to get to it (user POV)

- Open the executable AppImage in Thor Desktop Mode. Choose a game folder on first launch. Once the checks finish, choose how to sign in and select **Play**.
- Add the AppImage as a non-Steam game, then open it from Big Picture. Follow the [Steam shortcut setup](../../../../README.md#play-from-steam-big-picture).
- Open **Menu** before entering the world or **Settings** in-world. Use **Companion display** to pick **Upper display**, **Lower display**, or **Windowed** when a second monitor is present.
- Start just the companion with `--companion-only GAME_FLAVOR --display lower`, `--display upper`, or `--display windowed`.

## Driving it with the AppImage and Thor displays

- **Prepare.** Run the [README build commands](../../../../README.md#build-the-appimage) on AArch64 when verifying a source change. Set up the [tested runtime and driver](../../../../docs/ui-parity.md#current-thor-checkpoint) for the physical Thor. Use a disposable game copy and fresh absolute XDG data, configuration, and state directories when testing installations or persistence.
- **Launch.** From Desktop Mode, open `./dist/DS-Forever-Armada-aarch64.AppImage --choose`. Select the folder containing `.build.info`, and start the game. Wait for the official WoW sign-in form on the upper display and the illustrated companion on the lower display. Check `_forever_/Interface/AddOns/WowCompanion` and the launcher's `session.log`. After world entry with the account owner, confirm the game writes WCB1 records under `_forever_/Logs/General.log`.
- **Place.** Capture both physical displays during setup, sign-in, and world entry. In the companion, open **Settings** and select each display option. Confirm the companion moves and the game stays usable. Repeat with one display to check the windowed fallback and with the companion-only entry point.
- **Steam.** Launch the shortcut in Big Picture with one exposed display, then with two. Check that the first launch opens only WoW and the second opens the companion on the other display. Verify Steam Input and the overlay using the configured controller layout.
- **Exit.** Exit the game through WoW. Observe the launcher-owned companion close. A normal Desktop Mode launch returns to setup with **Play** and the stored game root and region. Stop a separately launched companion through **Close companion**.
- **Compare.** For release parity, collect the matching Android and Armada `top.png` and `bottom.png` pairs described in the [parity gate](../../../../docs/ui-parity.md#visual-reference) and run `armada/compare-screens.sh` on the pair of capture directories.

## Check the AppImage on one display

On an AArch64 desktop, run the built AppImage with an empty game log directory and a disposable profile.

```bash
(
    set -e
    scratch=$(mktemp -d)
    trap 'rm -rf -- "$scratch"' EXIT
    mkdir -p "$scratch/_forever_/Logs"
    XDG_DATA_HOME="$scratch/data" XDG_CONFIG_HOME="$scratch/config" \
        XDG_STATE_HOME="$scratch/state" XDG_CACHE_HOME="$scratch/cache" \
        APPIMAGE_EXTRACT_AND_RUN=1 ./dist/DS-Forever-Armada-aarch64.AppImage \
        --companion-only "$scratch/_forever_" --display lower
)
```

Check that **Waiting for the world.** appears in a window and **Menu** has no display dropdown. Choose **Close companion** and check that the command exits successfully.

## Gotchas

- Fullscreen placement, graphics, Steam Input, touch delivery, and Android parity require the physical setup.
- The patched Proton, graphics libraries, and Turnip driver are external to the AppImage. Record the versions and any manual setup when reporting the launch.
- Dismiss only the game and the companion from your verification run. Keep other sessions and the player's original game files separate.
