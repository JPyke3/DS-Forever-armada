---
name: verify-armada
description: Verify DS Forever Armada's launcher and second-screen WoW companion using a private graphical session, a disposable game log, and labeled UI evidence. Use when changing setup, sign-in, companion rooms, display placement, or input.
---

# Verify DS Forever Armada

Read the [feature map](features/README.md) and the entry for your change. Run commands from the Armada fork root, the directory containing `armada/Cargo.toml`. The separate upstream checkout contains the Android reference.

## Launch

Use Linux with Bash, Git, Xvfb, xauth, mcookie, dbus-run-session, Python 3, xdotool, and ImageMagick's `import`. On Fedora the display package is `xorg-x11-server-Xvfb`.

```bash
cargo build --locked --release --manifest-path armada/Cargo.toml
.agents/skills/verify-armada/scripts/session launcher
.agents/skills/verify-armada/scripts/session launcher-ready
.agents/skills/verify-armada/scripts/session companion
```

Run one session at a time. Each opens a shell with `armada-ui` on `PATH`. Use `launcher` for empty-profile setup, `launcher-ready` for Play and optional Battle.net login, or `companion` for a windowed companion with an empty `Logs/` directory.

Each session owns its X display, session bus, home directory, and XDG directories. The ready profile uses an empty game executable and a Proton stub that exits with status 125 when you select **Play**. **Install directly** still contacts the Blizzard downloader. Use the [physical Thor procedure](features/local-play.md) for live installation or play.

Set `ARMADA_BINARY` to an executable built at a different path. To check a package, extract the AppImage and set `ARMADA_BINARY` to the extracted `AppRun`. Both entry points use the same fixtures.

Xvfb runs without a window manager on a single `1920x1080` (`16:9`) screen by default. Override `ARMADA_SCREEN_SIZE` (for example `ARMADA_SCREEN_SIZE=1240x1080`) when matching another display. Resize the window with `armada-ui resize <width> <height>` to check display scaling at the target device aspect ratios:

| Target surface | Size | Aspect | Where it runs |
| --- | --- | --- | --- |
| Upper / desktop display | `1920x1080` | `16:9` | Launcher setup, Ready, game (`gxWindowedResolution`), and upper-screen companion |
| Thor lower display | `1240x1080` | `31:27` | Lower-screen setup status, Gaming Mode (`--display gaming-mode`), and lower companion |
| Windowed companion | `760x662` | `31:27` | Default windowed companion (`REFERENCE_LAYOUT_SIZE`, `ui_scale = 1.0`) |

Xvfb exposes one RandR output (`Monitors: 1`), so dual-screen placement (`desktop_split` on X11, `gamescope-secondary` in Thor Gaming Mode, and **Upper** / **Lower** choices in **Companion display**) requires a physical dual-display or Thor run in [Play on the Thor displays](features/local-play.md). Scaling and layout fit at `1920x1080`, `1240x1080`, and `760x662` are verified directly in Xvfb.

Doctor can pass while `armada-ui snapshot` saves a black window. If `app.log` says EGL could not get a DRI3 device, Vulkan did not draw into Xvfb. Stop that session and relaunch it with `ICED_BACKEND=tiny-skia`, then run Doctor again before driving.

```sh
armada-ui resize 1920 1080
armada-ui resize 1240 1080
```

For a scripted run, pass a command after the session name. For the [companion log replay](features/companion-dashboard.md#replay-the-game-log), you can pass `session companion bash -e` and pipe in the replay commands.

## Doctor

Run `armada-ui doctor` inside each session before driving it. It checks for the expected window owned by the session process and records the entry point, checkout revision, display, and process ID. On failure, read `app.log` and `xvfb.log` in the printed evidence directory.

After Doctor, check the first prompt. Use `armada-ui snapshot` to capture it.

- `launcher` runs the startup check and shows **Where is WoW Forever?**. A tagged AppImage with no setup flags shows **Checking for an Armada update** first. `--choose` skips that check. The session binary is not an AppImage, so this prompt is the one Doctor expects. See [Set up WoW Forever](features/setup.md).
- `launcher-ready` runs the startup checks and shows **Play WoW Forever**, with **Play** focused and **Battle.net login** available.
- `companion` shows **Waiting for the world.**

## Drive

```bash
window=$(armada-ui window)
armada-ui snapshot 01-initial
```

Inspect the window screenshot before selecting a control. For a click, replace `X Y` with the control's window coordinates.

```bash
xdotool windowfocus "$window" mousemove --window "$window" X Y sleep 0.15 mousedown 1 sleep 0.12 mouseup 1
xdotool windowfocus "$window" key Escape
```

Record the action in `actions.log` and check the next screenshot or the matching profile or session file.

Write fixture records only to `"$ARMADA_GAME_FLAVOR/Logs/General.log"`.

## Evidence

Run `armada-ui snapshot 01-setup` to capture the state before and after an action. The driver captures the app window. Record any filesystem checks, fixture inputs, and CLI arguments used by the journey. For a launch or save, confirm the expected files or game state alongside the visible UI.

The session prints the path in `ARMADA_EVIDENCE`, a unique directory under `${XDG_STATE_HOME:-$HOME/.local/state}/verify-armada/` using the caller's XDG state directory. `run.txt` records the entry path, checkout revision, and session identity. For a build or AppImage from outside the checkout, record its build revision or SHA-256 digest alongside the run. `actions.log` records driver actions and assertions. Keep credentials, account identifiers, and private chat out of evidence.

## Cleanup

Exit the session shell or let the scripted command finish. The session stops its app, D-Bus session, and X server. It removes its XDG state and game fixture directory. Evidence remains in the path printed at launch. Confirm the scratch path recorded in `run.txt` is gone and the snapshots and logs still open. Run the same cleanup after a failed drive.
