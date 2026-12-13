# Set up WoW Forever

Choose a region and use an existing Windows ARM64 client or let Respec download and manage the game.

## Sub-features

- `setup-new` shows the region, Polestar, Forever Smart Graphics, install, and existing-folder controls on first launch.
- `setup-folder` opens and cancels folder selection or proceeds with the selected client.
- `setup-ready` runs the startup checks and offers **Play** with native game sign-in by default.
- `setup-install` reports download progress and retains cached metadata and completed indexes when cancelled.
- `setup-update` checks and updates a managed installation.

## How to get to it (user POV)

- On first launch, select **Game → Game region**. Choose **Install directly** or **Choose folder**. Open **Add-ons** for **Respec enhancements**, **Polestar**, and **Smart Graphics**.
- With a configured client, use **Game** for **Play WoW Forever**, **Battle.net login**, **Game region**, and **Launch checks**. Open **System** for **Proton version**, **Choose folder**, or **Quit launcher**. A managed client also offers **Check for updates**.
- After setup, open **Graphics** for **Vela**, **3D render scale**, **Frame limit**, **Video memory cap**, **Low-memory graphics**, or **Use recommended settings**. Check the frame-limit hint with Smart mode on. It should match the saved frame-limit policy.
- Use `--game-root` for a specific existing client, `--download` to install at the default path, or `--update` for a managed client. Each requests a game launch after preparation. Use `--choose` for interactive setup or `--region eu` to select EU.

## Verify setup

Use the [window driver](../SKILL.md#drive). In `session launcher`, run `armada-ui doctor` and capture **Game region** over black with animated fairy sparks. Capture another frame without moving focus to confirm the sparks move. Select **EU** and confirm focus moves to **Install directly**. Open the prompt, then cancel without downloading. Check both optional add-ons in **Add-ons**. Return to **Game** and select **Choose folder**. Select **Use folder** with an empty path and capture **Enter the path to the folder containing .build.info and Data.** Choose **Cancel** and check that the form closes and `settings.json` is absent. **Browse…** requires a desktop file chooser portal.

In `session launcher-ready`, run `armada-ui doctor` and confirm **Play WoW Forever** has the ruby focus. Check the following paths at `1920x1080` and at a smaller window size.

1. Press Right, Down, and Enter. In **3D render scale**, select **67%**. Confirm the row shows **67%** and `settings.json` contains `"game_resolution":"720p"`. Open the choices again and cancel a change with Escape.
2. Press Space and then Down. Confirm the ring highlights **Add-ons**. Press Enter. Use **Q** to return to **Graphics** and confirm **3D render scale** still has focus.
3. Click **System**, then **Proton version**. Confirm the fixture override and cancel. Press Escape to return to **Game**. Check **Launch checks** and **Battle.net login**.
4. Return to **Play WoW Forever** and launch. Capture the stub's status 125 error. Run Doctor again before **Try again**.

On the device, test the D-pad, left stick, and bumpers. Press **Start**, aim at a section, and release the stick. Confirm the selected section opens. Use the D-pad and **A** to select a different section. Check that **B** cancels the ring.

Start Respec with cached game art. Confirm the fairy reveals the paintings and that Crossbar rows and button hints remain readable. On two displays, check for animation on both the upper launcher and the lower checks screen.

## Installation and updates on Thor

- **Install and retry.** On Thor with a usable runtime and empty profile, choose **Install directly**. Capture progress and cancel before the install commits. Check that any completed files under `Data/config` or `Data/indices` survive cancellation. Relaunch and complete the install. Check `.build.info`, `Data/`, and `_forever_/Wow-arm64.exe` in the selected root.
- **Select and update.** Select a disposable managed installation with **Use folder**. Use its installed region. Check the same path and region in `settings.json` after successful preparation. When the build changes, expect **The game needs an update**. Select **Update** there or **System → Check for updates**. Compare the version, build key, and CDN key in `.build.info` before and after. A key change can require an update at the same version. Confirm **Play** becomes available after the update.

## Gotchas

- The private sessions cover setup, Ready, and failure recovery with a stub. Use Thor and a usable runtime to verify a full install and launch. Check the frame-limit message with Forever Smart Graphics running in the game.
- The main launcher shows progress while preparing the client or starting the game. On X11 with two distinct outputs and in Thor Gaming Mode, the main controls open on the upper display. The lower display shows contextual checks and touch shortcuts. Wayland desktop startup uses one window.
- **Check for updates** requires a configured root with `.ds-streamed`. An update proof also needs a different remote build.
