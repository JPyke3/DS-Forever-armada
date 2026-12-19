# Set up WoW Forever

Choose a region and use an existing Windows ARM64 client or let Respec download and manage the game.

## Sub-features

- `setup-new` shows region, install and folder controls on first launch. Polestar and Forever Smart Graphics are optional on every display.
- `setup-folder` opens and cancels folder selection or proceeds with the selected client.
- `setup-ready` runs the startup checks and offers **Play** with native game sign-in by default.
- `setup-install` reports download progress and retains cached metadata and completed indexes when cancelled.
- `setup-update` checks and updates a managed installation.

## How to get to it (user POV)

- Open the AppImage with an empty profile. Choose **Install directly** or **Choose folder** on **Where is WoW Forever?**
- With a configured client, select **Play** after the startup checks. Check **Game → Choose folder**, **Settings → Game region** and **Battle.net**. A managed client also has an **Update** action.
- Open **Add-ons → Smart Graphics → Install** to install the add-on. Open **Graphics** for the frame limit, the video memory cap, and low-memory graphics. While the companion reports Smart mode on, **Frame limit** keeps the saved choice and shows **Frame limit: set aside while smart mode is on**.
- Use `--game-root` for a specific existing client, `--download` to install at the default path, or `--update` for a managed client. Each requests a game launch after preparation. Use `--choose` for interactive setup or `--region eu` to select EU.

## Verify setup

Use the [window driver](../SKILL.md#drive). In `session launcher`, run `armada-ui doctor` and capture **Where is WoW Forever?**. Check the region buttons. Check both optional add-on choices with enhancements off. Select **Choose folder** to open **Select WoW Forever folder**. Select **Use folder** with the path empty and capture **Enter the path to the folder containing .build.info and Data.** Use the footer’s **Cancel** prompt and check that the form closes and `settings.json` is absent. Use the path field for an existing client. **Browse…** needs a desktop file chooser portal, which the private session does not start.

In `session launcher-ready`, wait for **Game** and confirm **Play** is focused. Press Left to open **Settings**. Check that **Graphics** is highlighted. Press Left again to open **Battle.net**. Use **Back**, then select **Play**. Capture the status 125 error. Run Doctor again before **Try again**.

Open **Graphics** and move through the list. Confirm that the gold cursor stays visible. Open a picker, move away from **Current** and go back. Check that the saved value stays unchanged and the original row regains focus. Repeat in **Game region** and **Proton version**.

## Pre-launch add-ons

Use `session launcher-forever prelaunch` with a release build, or use [the build container](../../../../docs/thor-build.md) and run `armada/tools/container verify-package`. The fixture includes an active synthetic WoW Forever build. Its empty Data directory cannot supply in-game art. The launcher fetches menu artwork separately from Blizzard.

Check the snapshots in order. **Play** starts focused. The WoW Forever crest sits above **Game**. On one display, check that **Settings → Experimental → Respec enhancements** starts at **Off**. With enhancements still off, open **Add-ons → Polestar** and check that **Install** has focus. The script selects **On** in Experimental, returns to **Game** and opens **Add-ons** under the spellbook. It switches back to **Off** at compact size before exit. Compare each category with **Settings**. The gold pointer and highlight should stay in place. The add-on status should align with the right edge of the list. Choose **Spoken**, change **Stop speech on B, Decline or close**, then use **Back** twice. Focus should return first to Spoken and then to Play. The script checks the saved option and continues through sign-in selection. Compare the compact folder field at the beginning and end of its path. All characters must stay inside the field. On each detail screen, check that the parent icon stays bright and the category arrows disappear. Check that **Back** restores the arrows and focus. Check that Back appears in the footer and that Up from Play reaches **Exit launcher**. Confirm that selecting it closes the launcher without starting WoW. The display driver uses arrow keys, Return and Escape through the launcher’s controller action handler.

For a manual run, use a disposable game folder. Scroll to **Import ZIPs…** and check that the selection stays visible. A native file chooser requires a working desktop portal. Review a ZIP containing a harmless test add-on, confirm the destination, and verify that removal defaults to **Keep it**. Confirm the backup only for the test add-on. In Gaming Mode, check that the lower display keeps the logo and Play stays unavailable during changes.

## Installation and updates on Thor

- **Install and retry.** On Thor with a usable runtime and empty profile, choose **Install directly**. Capture progress and cancel before the install commits. Check that any completed files under `Data/config` or `Data/indices` survive cancellation. Relaunch and complete the install. Check `.build.info`, `Data/`, and `_forever_/Wow-arm64.exe` in the selected root.
- **Select and update.** Select a disposable managed installation with **Use folder**. Use its installed region. Check the same path and region in `settings.json` after successful preparation. When the build changes, expect **The game needs an update**. Select **Update** there or from **Game**. Compare the version, build key, and CDN key in `.build.info` before and after. A key change can require an update at the same version. Confirm **Play** becomes available after the update.

## Gotchas

- The private sessions cover setup, Ready, and failure recovery with a stub. Use Thor and a usable runtime to verify a full install and launch. Check the frame-limit message with Forever Smart Graphics running in the game.
- The main launcher shows progress while preparing the client or starting the game. On X11 with two distinct outputs and in Thor Gaming Mode, the main controls open on the upper display. The lower display shows the dim Respec logo. Wayland desktop startup uses one window.
- **Update** requires a configured root with `.ds-streamed`. An update proof also needs a different remote build.
