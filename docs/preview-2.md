# Armada preview 2 checkpoint

This checkpoint preserves the Linux port of DS Forever 1.0.46 for the next development session. It is not a stable release. The [source and UI parity reference](ui-parity.md) defines the release gates.

## What changed

- Added managed client update checks, recoverable updates, and dependency add-on setup. The Secret Service implementation is present, but the launcher does not reuse saved credentials in this preview.
- Added source-derived companion rooms, terrain and action art from the player's install, and the original waiting-row proportions.
- Ported the DS Forever sign-in keyboard layout. The input helper uses a private FIFO to post key messages to the selected WoW window. It does not save typed text.
- Applied the original gamepad launch settings and kept the original bundled controller Lua. The Thor's Xbox-compatible output is a transport, not a replacement for `PadMap.lua`.

## Verification boundary

On a physical Thor, the patched compatibility stack reached the official WoW Forever sign-in screen. The companion was replaced without restarting the game. A separate Wine fixture on the Thor received test characters from the input helper. Desktop fixtures checked the keyboard controls and waiting-row geometry. None of these checks establishes that the game accepts typed input or that its add-ons run in-world.

## Where to resume

1. Use the tested external compatibility stack. Verify first launch and startup selection with a clean install and a fresh Proton prefix.
2. Verify the custom keyboard against the live game without recording credentials. Port the adjacent Trackpad tab and the original controller keyboard shortcuts.
3. Enter the world and correlate physical input with `padmap`, `barcmd`, `facecast`, and `holdcast` records. Implement the original focus and hold-to-cast behavior where it is missing.
4. Reproduce Android's independent game render size. Capture matching Android and Armada states before claiming visual parity.
