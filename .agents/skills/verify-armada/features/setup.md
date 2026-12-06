# Set up WoW Forever

Choose a region and use an existing Windows ARM64 client or let Armada download and manage the game.

## Sub-features

- `setup-new` shows the region, Polestar, Forever Smart Graphics, install, and existing-folder controls on first launch.
- `setup-folder` opens and cancels folder selection or proceeds with the selected client.
- `setup-ready` runs the startup checks and offers **Play** after a sign-in choice.
- `setup-install` reports download progress and retains cached metadata and completed indexes when cancelled.
- `setup-update` checks and updates a managed installation.

## How to get to it (user POV)

- Open the AppImage with an empty profile. Choose **Install directly** or **Choose folder** on **Where is WoW Forever?**
- With a configured client, choose how to sign in after the startup checks, then select **Play**. Open **Menu** for folder, region, and login options. Open **Graphics** there to change the Forever Smart Graphics option. A managed client also has an **Update** action.
- Use `--game-root` for a specific existing client, `--download` to install at the default path, or `--update` for a managed client. Each requests a game launch after preparation. Use `--choose` for interactive setup or `--region eu` to select EU.

## GTK fixture

- **First launch.** Start `session launcher` and run `armada-ui doctor`. Check `armada-ui expect 'combo box' 'Game region'` and `armada-ui expect label US`. Check both **Install the Polestar quest guide** and **Install Forever Smart Graphics** as `check box` controls. Capture `armada-ui snapshot first-launch`.
- **Folder chooser.** Run `armada-ui click button 'Choose folder'` and `armada-ui expect dialog 'Select WoW Forever folder'`. Capture the chooser. Run `armada-ui click button Cancel` and `armada-ui absent dialog 'Select WoW Forever folder'`. Confirm `"$XDG_CONFIG_HOME/ds-forever-armada/settings.json"` is absent.
- **Ready and retry.** Start `session launcher-ready`, run `armada-ui doctor`, and expect **Your Battle.net login**. Select **Play without**. Open **Menu**, then select **Back** and **Play**. Expect **WoW Forever couldn’t start** because the fixture Proton exits with status 125. Run Doctor again before **Try again**.

## Iced fixture

Use the [Iced driver](../SKILL.md#iced-with-xdotool). Capture **How do you want to play?** in `session launcher`. Click **Remote** and confirm the chooser stays open. Select **Local** and check the region buttons and both add-on options. Select **Choose folder** to open the path form. Select **Use folder** with the path empty and capture the missing-path error. Choose **Cancel** and check that the form closes and `settings.json` is absent. Use the path field for an existing client. **Browse…** needs a desktop file chooser portal, which the private session does not start.

In `session launcher-ready`, select **Local**, then **Play without** and open **Menu**. Check **Setup options** and **Change login**. Select **Back**, then **Play**. Capture the status 125 error. Run Doctor again before **Try again**.

## Installation and updates on Thor

- **Install and retry.** On Thor with a usable runtime and empty profile, choose **Install directly**. Capture progress and cancel before the install commits. Check that any completed files under `Data/config` or `Data/indices` survive cancellation. Relaunch and complete the install. Check `.build.info`, `Data/`, and `_forever_/Wow-arm64.exe` in the selected root.
- **Select and update.** Select a disposable managed installation with **Use folder**. Use its installed region. Check the same path and region in `settings.json` after successful preparation. When the build changes, expect **The game needs an update**. Select **Update** there or from **Menu**. Compare the version, build key, and CDN key in `.build.info` before and after. A key change can require an update at the same version. Confirm **Play** becomes available after the update and the sign-in choice.

## Gotchas

- The private sessions cover the chooser, setup prompts, and failure recovery with a stub. Use Thor and a usable runtime to verify a full install and launch.
- GTK can split the startup checks and setup across two displays. Iced splits setup on X11 with two distinct outputs. On Wayland, Iced shows the checks and the prompt in one window.
- **Update** requires a configured root with `.ds-streamed`. An update proof also needs a different remote build.
