# Armada TapPad transport

`InputControls` maps four buttons to the game's `uisw` row for the player and target frames. The companion also uses the add-on's `ui` row to change the controller HUD layout bit while the mirrored HUD is available on the lower display. The same native helper posts individual key messages for the DS Forever keyboard. Both paths use a private FIFO and target the selected WoW executable.

## Integration contract

- Build `post.exe` with `bash armada/touch/build-post.sh /absolute/output/post.exe`. Set `APPIMAGE_TOUCH_HELPER` to that path when packaging the AppImage.
- The companion's [input controller](../src/input_controls.rs) checks each fresh log update before sending a request. Its worker binds to the selected WoW session and posts through [WinePost](../src/platform/touch.rs). A successful post means Wine accepted the messages. Verify the game response in the log.
- When the mirrored HUD is active, the companion can hide the stock gamepad bar, button legend, and their buff and XP groups. It waits for the add-on's reply and asks to restore a hide it owns when the companion closes. Logging out or reloading clears that session's hide.

## Wire and window checks

`TapPad.describe()` is an in-game Lua API. The desktop app does not call it. `Hub.lua` puts its result at `hub.pad` and puts the switch names and column numbers at `hub.sw.cols`. `Sink.lua` writes the timestamped `WCB1|seq|part/total|json` fragments via `C_Log.LogMessage`. The reader requires a Hub document written after attachment. It drops the layout on logout, read errors, or rotation and expires it after 20 seconds. It uses the row's published `sizes` bound and `off` position. It refuses a mismatched switch mapping or an aim outside the published pad band.

The Proton helper needs the existing `_forever_` ARM64 game process, prefix, and user-owned Wine server socket. It selects one visible, enabled WoW top-level window by exact executable path. It checks the process predates the Hub document and rechecks window identity and client dimensions before posting. It sends `WM_MOUSEMOVE`, `WM_LBUTTONDOWN`, and `WM_LBUTTONUP` to that HWND. It never raises or focuses the window, moves the desktop pointer, or sends input to another application.

## Verification boundary

An isolated ARM64 Wine field on the Thor received test characters through the helper. On a live WoW Forever session, the Thor's add-on acknowledged `ui:2` and `ui:0` and reported the controller HUD hidden and restored.

The Rust tests exercise log-based input checks and the keyboard worker. `test_post.c` checks the native helper against fake Win32 APIs. To check a player or target frame on a working client, activate its button and look for `hub.rx.last` reporting `uisw:<column>` and the matching `hub.sw.player` or `hub.sw.target` state.
