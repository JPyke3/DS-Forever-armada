---
name: verify-armada
description: Verify DS Forever Armada's launcher and second-screen WoW companion using a private graphical session, a disposable game log, and labeled UI evidence. Use when changing setup, sign-in, companion rooms, display placement, or input.
---

# Verify DS Forever Armada

Read the [feature map](features/README.md) and the entry for your change. Run commands from the Armada fork root, the directory containing `armada/Cargo.toml`. The separate upstream checkout contains the Android reference.

## Launch

Use a Linux host with Bash, Git, Xvfb, xauth, mcookie, dbus-run-session, xdotool, and ImageMagick. On Fedora the display package is `xorg-x11-server-Xvfb`.

```bash
cargo build --locked --release --manifest-path armada/Cargo.toml
.agents/skills/verify-armada/scripts/session launcher
.agents/skills/verify-armada/scripts/session launcher-ready
.agents/skills/verify-armada/scripts/session companion
```

Run one session at a time. Use `launcher` for empty-profile setup, `launcher-ready` for sign-in and Play, or `companion` for a windowed companion with an empty `Logs/` directory. Set `ARMADA_BINARY` to test an executable built at a different path. For a packaged check, extract the AppImage and set `ARMADA_BINARY` to the extracted `AppRun`.

Each session owns its X display, session bus, home directory, and profile. The ready profile uses an empty game executable and a Proton stub that exits with status 125 when you select **Play**. **Install directly** still contacts the Blizzard downloader. Use the [physical Thor procedure](features/local-play.md) for live installation or play.

## Drive and capture

Inside the session, find the window by its title and process ID. Use `^DS Forever Companion$` for the companion.

```bash
window=$(timeout 10s xdotool search --sync --onlyvisible --all --limit 1 --pid "$ARMADA_APP_PID" --name '^DS Forever Armada$')
xdotool getwindowgeometry "$window"
import -window "$window" "$ARMADA_EVIDENCE/01-initial.png"
```

Inspect the screenshot to locate the control. Use `xdotool mousemove --window "$window" X Y click 1` for a click and `xdotool windowfocus "$window" key Escape` for a key. Record the action in `actions.log`. Capture the result and check the relevant profile or game file when verifying a save or launch.

Xvfb runs without a window manager. If fullscreen setup stays clipped, run `xdotool windowsize "$window" 1240 1080` before capturing it.

To run a scripted journey, pass a command after the session name. For example, use `session companion bash -e` with a here-document. The session prints `ARMADA_EVIDENCE`, a unique directory under the caller's `${XDG_STATE_HOME:-$HOME/.local/state}/verify-armada/`. Read `run.txt` for the revision and process ID and `app.log` and `xvfb.log` for startup errors. Keep credentials, account identifiers, and private chat out of evidence.

## Cleanup

Exit the session shell or let the scripted command finish. The session stops its app, D-Bus session, and X server. Check that the scratch path in `run.txt` is gone and the evidence still opens.
