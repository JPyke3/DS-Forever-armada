---
name: verify-armada
description: Verify DS Forever Armada's GTK launcher and second-screen WoW companion using a private graphical session, a disposable game log, and labeled UI evidence. Use when changing setup, sign-in, companion rooms, display placement, or input.
---

# Verify DS Forever Armada

Read the [feature map](features/README.md) and the entry for your change. Run commands from the Armada fork root, the directory containing `armada/launcher.py`. The separate upstream checkout contains the Android reference.

## Launch

Use a Linux host with Bash, Git, Xvfb, xauth, mcookie, dbus-run-session, gdbus, and AT-SPI 2. Install xdotool for the keyboard shortcut checks. The system Python needs PyGObject with the GTK 4 and Atspi typelibs, Cairo, and Pillow with XCB support. On Fedora the display package is `xorg-x11-server-Xvfb`. If your distribution puts `at-spi2-registryd` outside `/usr/libexec` or `/usr/lib/at-spi2-core`, set `ARMADA_ATSPI_REGISTRY` to its executable path.

```bash
.agents/skills/verify-armada/scripts/session launcher
.agents/skills/verify-armada/scripts/session launcher-ready
.agents/skills/verify-armada/scripts/session companion
```

Run one command at a time in the same terminal. Each opens a shell with `armada-ui` on `PATH`. Use `launcher` for empty-profile setup and `launcher-ready` for the sign-in and Play prompts. Use `companion` to start a windowed companion with an empty `Logs/` directory. The sessions use the source entry points invoked by [AppRun](../../../armada/AppRun).

Each session owns its X display, session bus, and data directories. The system bus and real Proton are unavailable. The ready profile uses an empty game executable and a stub that exits with status 125 if you press **Play**. **Install directly** still contacts the Blizzard downloader. Use the [physical Thor procedure](features/local-play.md) for live installation or play.

To verify a Rust build, set `ARMADA_BINARY` to the absolute path to the native executable. For a packaged check, extract the AppImage and use `squashfs-root/armada/ds-forever-armada`. The session still uses the same profile and game-log fixtures.

Xvfb runs without a window manager. If fullscreen setup stays clipped, size the launcher window before capturing it.

```sh
window=$(xdotool search --onlyvisible --name '^DS Forever Armada$' | head -1)
xdotool windowsize "$window" 1240 1080
```

For a scripted run, pass a command after the session name. For example, use `session companion bash -e` with a here-document as shown in [Companion dashboard](features/companion-dashboard.md).

## Doctor

Run `armada-ui doctor` inside the session. It checks that the source process you launched still owns the expected accessible window. It reports the entry point, checkout revision, display, and process ID. On failure, read `app.log`, `atspi.log`, and `xvfb.log` in the printed evidence directory.

After Doctor, wait for the first prompt for your session.

- `launcher` waits for `armada-ui expect label 'Where is WoW Forever?'`.
- `launcher-ready` waits for `armada-ui expect label 'Your Battle.net login'`.
- `companion` waits for `armada-ui expect label 'Waiting for the world.'`.

## Drive

- Run `armada-ui tree` to find visible roles, names, and descriptions in your app.
- Run `armada-ui click button 'Choose folder'` or `armada-ui click button Menu` in the corresponding surface. The driver activates the named GTK control through AT-SPI. Use the exact role and name or description shown by `tree`.
- Run `armada-ui expect dialog 'Select WoW Forever folder'` to wait for a visible result. Use `armada-ui absent dialog 'Select WoW Forever folder'` after dismissing it.
- Write fixture records only to `"$ARMADA_GAME_FLAVOR/Logs/General.log"`. The companion reads the same path when the real game writes it.
- Use `xdotool` inside the session for keyboard shortcuts or controls drawn without accessible nodes. Identify the window by its title and record the input in `actions.log`.

## Evidence

Run `armada-ui snapshot 01-setup` to retain the actual X display and the visible accessibility tree. Capture the state before and after the action. Record any filesystem checks, fixture inputs, and CLI arguments used by the journey. For a launch or save, confirm the expected files or game state separately from the visible UI.

The session prints the path in `ARMADA_EVIDENCE`, a unique directory under `${XDG_STATE_HOME:-$HOME/.local/state}/verify-armada/` using the caller's XDG state directory. `run.txt` records the source, revision, and session identity. `actions.log` records driver actions and assertions. The AppImage and physical Thor procedures have separate prerequisites. Keep credentials, account identifiers, and private chat out of evidence.

## Cleanup

Exit the session shell or let the scripted command finish. The session stops its app, accessibility registry, D-Bus session, and X server. It removes its XDG state and game fixture directory. Evidence remains in the path printed at launch. Confirm the scratch path recorded in `run.txt` is gone and the snapshots and logs still open. Run the same cleanup after a failed drive.
