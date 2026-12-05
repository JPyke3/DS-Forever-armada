# Play on the Thor displays

The launcher starts the game through ARM64 Proton and places the companion on the other display. A one-display session keeps the companion windowed.

## Sub-features

- `play-appimage` starts the selected ARM64 client and prepares the add-ons.
- `play-displays` places setup and play windows and switches the companion display.
- `play-exit` closes the launcher-owned companion after WoW exits.

## How to get to it (user POV)

- Open the executable AppImage in Thor Desktop Mode. Choose a game folder on first launch or use **Play** after opening with `--choose`.
- Open **Menu** before entering the world or **Settings** in-world. Use **Companion display** to pick **Upper display**, **Lower display**, or **Windowed** when a second monitor is present.
- Start just the companion with `--companion-only GAME_FLAVOR --display lower`, `--display upper`, or `--display windowed`.

## Driving it with the AppImage and Thor displays

- **Prepare.** Run the [README build commands](../../../../README.md#build-the-appimage) on AArch64 when verifying a source change. Set up the [tested runtime and driver](../../../../docs/ui-parity.md#current-thor-checkpoint) for the physical Thor. Use a disposable game copy and fresh absolute XDG data, configuration, and state directories when testing installations or persistence.
- **Launch.** From Desktop Mode, open `./dist/DS-Forever-Armada-aarch64.AppImage --choose`. Select the folder containing `.build.info`, and start the game. Wait for the official WoW sign-in form on the upper display and the illustrated companion on the lower display. Check `_forever_/Interface/AddOns/WowCompanion` and the launcher's `session.log`. After world entry with the account owner, confirm the game writes WCB1 records under `_forever_/Logs/General.log`.
- **Place.** Capture both physical displays during setup, sign-in, and world entry. In the companion, open **Settings** and select each display option. Confirm the companion moves and the game stays usable. Repeat with one display to check the windowed fallback and with the companion-only entry point.
- **Exit.** Exit the game through WoW. Observe the launcher-owned companion close and check that **Play** can start a new session with the stored game root and region. Stop a separately launched companion through **Close companion**.
- **Compare.** For release parity, collect the matching Android and Armada `top.png` and `bottom.png` pairs described in the [parity gate](../../../../docs/ui-parity.md#visual-reference) and run `armada/compare-screens.sh` on the pair of capture directories.

## Gotchas

- The Xvfb session exercises a single windowed display. It cannot prove fullscreen placement, Proton, the AppImage packaging, touch delivery, or Android parity.
- The patched Proton, graphics libraries, and Turnip driver are external to the AppImage. Record the versions and any manual setup when reporting the launch.
- Dismiss only the game and the companion from your verification run. Keep other sessions and the player's original game files separate.
