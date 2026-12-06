---
name: verify-armada
description: Verify DS Forever Armada's launcher and second-screen WoW companion using a private graphical session, a disposable game log, and labeled UI evidence. Use when changing setup, sign-in, companion rooms, display placement, or input.
---

# Verify DS Forever Armada

Read the [feature map](features/README.md) and the entry for your change. Run commands from the Armada fork root, the directory containing `armada/launcher.py`. The separate upstream checkout contains the Android reference.

## Launch

Use a Linux host with Bash, Git, Xvfb, xauth, mcookie, dbus-run-session, system Python, and xdotool. On Fedora the display package is `xorg-x11-server-Xvfb`. The GTK release also needs gdbus, AT-SPI 2, the GTK 4 and Atspi typelibs, Cairo, and Pillow with XCB support. Set `ARMADA_ATSPI_REGISTRY` if your distribution installs `at-spi2-registryd` outside `/usr/libexec` and `/usr/lib/at-spi2-core`. The Iced preview needs ImageMagick's `import` command for screenshots.

```bash
.agents/skills/verify-armada/scripts/session launcher
.agents/skills/verify-armada/scripts/session launcher-ready
.agents/skills/verify-armada/scripts/session companion
```

Run one command at a time in the same terminal. Each opens a shell with `armada-ui` on `PATH`. Use `launcher` for empty-profile setup and `launcher-ready` for the sign-in and Play prompts. Use `companion` to start a windowed companion with an empty `Logs/` directory. The sessions use the source entry points invoked by [AppRun](../../../armada/AppRun).

Each session owns its X display, session bus, home directory, and XDG directories. The system bus and real Proton are unavailable. The ready profile uses an empty game executable and a stub that exits with status 125 if you press **Play**. **Install directly** still contacts the Blizzard downloader. Use the [physical Thor procedure](features/local-play.md) for live installation or play.

To verify the Iced Rust preview, build with `cargo build --locked --release --manifest-path armada/Cargo.toml`. Set `ARMADA_BINARY` to the absolute path to the executable in the build output directory. For a packaged check, extract the Iced AppImage and set `ARMADA_BINARY` to the absolute path to `squashfs-root/AppRun`. Both builds use the same profile and game-log fixtures.

Xvfb runs without a window manager. If fullscreen setup stays clipped, size the launcher window before capturing it.

```sh
window=$(xdotool search --onlyvisible --name '^DS Forever Armada$' | head -1)
xdotool windowsize "$window" 1240 1080
```

For a scripted run, pass a command after the session name. For example, use `session companion bash -e` with a here-document as shown in [Companion dashboard](features/companion-dashboard.md).

## Doctor

Run `armada-ui doctor` inside each session before driving it. It checks for the expected window owned by the session process and records the entry point, checkout revision, display, and process ID. On failure, read `app.log` and `xvfb.log` in the printed evidence directory. For GTK, also read `atspi.log`.

After Doctor, check the first prompt. Use `armada-ui expect` for GTK and `armada-ui snapshot` for Iced.

- In Iced, both launcher fixtures start at **How do you want to play?** Select **Local** to continue.
- `launcher` shows **Where is WoW Forever?** at local setup.
- `launcher-ready` shows **Your Battle.net login** at local setup.
- `companion` shows **Waiting for the world.**

## Drive

### GTK with AT-SPI

- Run `armada-ui tree` to find visible roles, names, and descriptions in your app.
- Run `armada-ui click button 'Choose folder'` or `armada-ui click button Menu` in the corresponding surface. The driver activates the named GTK control through AT-SPI. Use the exact role and name or description shown by `tree`.
- Run `armada-ui expect dialog 'Select WoW Forever folder'` to wait for a visible result. Use `armada-ui absent dialog 'Select WoW Forever folder'` after dismissing it.
- Use `xdotool` inside the session for keyboard shortcuts or controls drawn without accessible nodes. Identify the window by its title and record the input in `actions.log`.

### Iced with xdotool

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

For either build, write fixture records only to `"$ARMADA_GAME_FLAVOR/Logs/General.log"`.

## Evidence

Run `armada-ui snapshot 01-setup` to capture the state before and after an action. GTK captures the X display and the visible accessibility tree. Iced captures the app window. Record any filesystem checks, fixture inputs, and CLI arguments used by the journey. For a launch or save, confirm the expected files or game state alongside the visible UI.

The session prints the path in `ARMADA_EVIDENCE`, a unique directory under `${XDG_STATE_HOME:-$HOME/.local/state}/verify-armada/` using the caller's XDG state directory. `run.txt` records the entry path, checkout revision, and session identity. For an Iced build or AppImage from outside the checkout, record its build revision or SHA-256 digest alongside the run. `actions.log` records driver actions and assertions. Keep credentials, account identifiers, and private chat out of evidence.

## Cleanup

Exit the session shell or let the scripted command finish. The session stops its app, accessibility registry, D-Bus session, and X server. It removes its XDG state and game fixture directory. Evidence remains in the path printed at launch. Confirm the scratch path recorded in `run.txt` is gone and the snapshots and logs still open. Run the same cleanup after a failed drive.
