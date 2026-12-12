# Set up WoW Forever

Choose a region and use an existing Windows ARM64 client or let Armada download and manage the game.

## Sub-features

- `setup-new` shows the region, Polestar, Forever Smart Graphics, install, and existing-folder controls on first launch.
- `setup-folder` opens and cancels folder selection or proceeds with the selected client.
- `setup-ready` runs the startup checks and offers **Play** with native game sign-in by default.
- `setup-install` reports download progress and retains cached metadata and completed indexes when cancelled.
- `setup-update` checks and updates a managed installation.
- `setup-enhancements` turns **DS-Armada enhancements** off to hide the add-on toggles and skip the bundled add-ons on the next launch.
- `setup-update-check` offers **Try again** and **Play anyway** when the online update check fails.
- `setup-armada-update` checks a tagged AppImage for a newer Armada release before the WoW checks.
- `setup-china` stops setup for a mainland China install instead of launching it.

## How to get to it (user POV)

- Open the AppImage with an empty profile. Choose **Install directly** or **Choose folder** on **Where is WoW Forever?**
- With a configured client, select **Play** after the startup checks. Open **Menu** for folder, region, and login options. A managed client also has an **Update** action.
- Open **Graphics** for **Install Forever Smart Graphics**, the frame limit, the video memory cap, and low-memory graphics. While the companion reports Smart mode on, **Frame limit** keeps the saved choice and shows **Frame limit: set aside while smart mode is on**. **Install Forever Smart Graphics** is on **Graphics** and on the first-launch folder page. It is not a separate **Menu** row.
- Open **Menu → Setup options** and use **DS-Armada enhancements**. While it is on, the folder page offers **Install the Polestar quest guide** and **Install Forever Smart Graphics**, and **Setup options** offers the Polestar toggle. Turning enhancements off hides those toggles. The next launch prepares the game without the bundled DS Forever add-ons and leaves the lower display available.
- A tagged AppImage with no setup flags checks GitHub before **Where is WoW Forever?**. The check page is **Checking for an Armada update**. A newer release shows **Armada update available** with **Update and restart** and **Skip for this launch**. A failed check shows **Armada update failed** and **Continue**. `--choose`, `--download`, `--update`, `--game-root`, and `--region` skip the check. The `session launcher` binary is not an AppImage, so Doctor still expects **Where is WoW Forever?**.
- Use `--game-root` for a specific existing client, `--download` to install at the default path, or `--update` for a managed client. Each requests a game launch after preparation. Use `--choose` for interactive setup or `--region eu` to select EU. `--region cn` does not open a window.

## Verify setup

Use the [window driver](../SKILL.md#drive). In `session launcher`, run `armada-ui doctor` and capture **Where is WoW Forever?**. Check the region buttons and both add-on options. Select **Choose folder** to open **Select WoW Forever folder**. Select **Use folder** with the path empty and capture **Enter the path to the folder containing .build.info and Data.** Choose **Cancel** and check that the form closes and `settings.json` is absent. Use the path field for an existing client. **Browse…** needs a desktop file chooser portal, which the private session does not start.

In `session launcher-ready`, wait for **Play WoW Forever** and confirm **Play** is focused. Open **Menu**. **Setup options** shows **Battle.net login**, region buttons **US**, **EU**, **Korea**, and **Taiwan**, and **DS-Armada enhancements** on, with the note **Use the companion and DS Forever add-ons.** Select **Back**, then **Play**. Capture the status 125 error (**WoW Forever couldn’t start**, with **Try again** and **Choose folder**). Run Doctor again before **Try again**.

`--region cn` exits before a window and prints **Mainland China (CN) requires NetEase browser sign-in. WoW’s in-game sign-in screen cannot complete it.** A saved CN region, a CN branch, or an inherited CN portal shows that same sentence on the folder page. The empty session has none of those.

**Update check failed** shows **The installed version may be too old to connect.** with **Try again** and **Play anyway**. That page is the failed online metadata check for a managed install, not the status 125 launch error. Reproducing it needs a `.ds-streamed` root whose update check cannot reach the network. The installer tests cover an unavailable check.

## Installation and updates on Thor

- **Install and retry.** On Thor with a usable runtime and empty profile, choose **Install directly**. Capture progress and cancel before the install commits. Check that any completed files under `Data/config` or `Data/indices` survive cancellation. Relaunch and complete the install. Check `.build.info`, `Data/`, and `_forever_/Wow-arm64.exe` in the selected root.
- **Select and update.** Select a disposable managed installation with **Use folder**. Use its installed region. Check the same path and region in `settings.json` after successful preparation. When the build changes, expect **The game needs an update**. Select **Update** there or from **Menu**. Compare the version, build key, and CDN key in `.build.info` before and after. A key change can require an update at the same version. Confirm **Play** becomes available after the update.

## Gotchas

- The private sessions cover setup, Ready, and failure recovery with a stub. Use Thor and a usable runtime to verify a full install and launch. Check the frame-limit message with Forever Smart Graphics running in the game.
- The main launcher shows progress while preparing the client or starting the game. On X11 with two distinct outputs and in Thor Gaming Mode, the main controls open on the upper display. The lower display shows contextual checks and touch shortcuts. Wayland desktop startup uses one window.
- **Update** requires a configured root with `.ds-streamed`. An update proof also needs a different remote build.
- The empty Xvfb profile does not show the tagged AppImage update, **Update check failed**, or a mainland China folder stop. Use the commands and page names above. A real managed install on Thor is what shows the network check and a full download.
