# Set up WoW Forever

Choose a region and use an existing Windows ARM64 client or let Armada download and manage the game.

## Sub-features

- `setup-new` shows the region, Polestar, install, and existing-folder controls on first launch.
- `setup-folder` opens and cancels folder selection or proceeds with the selected client.
- `setup-install` reports download progress and keeps downloaded data when cancelled.
- `setup-update` checks and updates a managed installation.

## How to get to it (user POV)

- Open the AppImage with an empty profile. Choose **Install directly** or **Choose folder** on **Where is WoW Forever?**
- Run the AppImage with `--choose` to reopen setup. If a managed client is configured, select **Play** or **Update and Play**.
- Use `--game-root` for a specific existing client, `--download` to install at the default path, or `--update` for a managed client. Use `--region eu` to select EU on launch.

## Driving it with AT-SPI and the AppImage

- **First launch.** Start `session launcher` and run `armada-ui doctor`. Check `armada-ui expect 'combo box' US` and `armada-ui expect 'check box' 'Install the Polestar quest guide'`. Capture `armada-ui snapshot first-launch`.
- **Folder chooser.** Run `armada-ui click button 'Choose folder'` and `armada-ui expect dialog 'Select WoW Forever folder'`. Capture the chooser. Run `armada-ui click button Cancel` and `armada-ui absent dialog 'Select WoW Forever folder'`. Confirm `"$XDG_CONFIG_HOME/ds-forever-armada/settings.json"` is absent.
- **Startup failure.** Run `armada-ui click button 'Install directly'` and expect the label `WoW Forever couldn’t start`. Capture the reason and repeat the action to verify it remains available. Check that `"$XDG_DATA_HOME/ds-forever-armada/game"` and `"$XDG_STATE_HOME/ds-forever-armada/session.log"` were not created.
- **Install and retry.** On Thor with a usable runtime and empty profile, choose **Install directly**. Capture progress, cancel an active download, and check the downloaded files remain. Relaunch and complete the install. Check `.build.info`, `Data/`, and `_forever_/Wow-arm64.exe` in the selected root.
- **Select and update.** On Thor, select a disposable existing installation with **Use folder**. Check the same path and region in `settings.json` after successful preparation. With a managed client, relaunch with `--choose`, confirm **Play** and **Update and Play**, and drive both when the build changes. Compare the installed build before and after. Capture any interrupted update message and verify recovery through **Update and Play**.

## Gotchas

- The private GTK session reports a runtime failure before it reaches the downloader. It can verify chooser cancellation and the install error. A successful install requires the Thor procedure.
- The startup checks window appears when GTK sees two stacked displays. The desktop session has one virtual display.
- **Update and Play** requires a configured root with `.ds-streamed` and a usable runtime. An update proof also needs a different remote build.
