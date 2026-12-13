# Armada preview 2 checkpoint

This checkpoint preserves the Linux port of DS Forever 1.0.46 for the next development session. It is not a stable release. The [source and UI parity reference](ui-parity.md) defines the release gates. Later companion work changed the controls in the resume list below. Use the [Respec verification skill](../.agents/skills/verify-armada/SKILL.md) for the current desktop and Thor checks. Map-first Home, persistent spell wings, the Start ring, Gaming Mode controller focus, and reviewing a spell binding before Save are already in the tree. Live hold-to-cast against WoW is still unverified. The lists below are this checkpoint, not the current gate.

## What changed

- Added managed client update checks, recoverable updates, and dependency add-on setup. The launcher stores a Battle.net login in the system wallet and reuses it for the same client.
- Added source-derived companion rooms, terrain and action art from the player's install, and the original waiting-row proportions.
- Ported the DS Forever sign-in keyboard layout. The input helper uses a private FIFO to post key messages to the selected WoW window. It does not save typed text.
- Applied the original gamepad launch settings and kept the original bundled controller Lua. The Thor's Xbox-compatible output is a transport, not a replacement for `PadMap.lua`.

## Verification boundary

On a physical Thor, the patched compatibility stack reached the official WoW Forever sign-in screen. The companion was replaced without restarting the game. A separate Wine fixture on the Thor received test characters from the input helper. Desktop fixtures checked the keyboard controls and waiting-row geometry. None of these checks establishes that the game accepts typed input or that its add-ons run in-world.

## Where to resume

1. Use the tested external compatibility stack. Verify first launch and startup selection with a clean install and a fresh Proton prefix.
2. Verify the custom keyboard and the Start ring's **Track Pad** against the live game without recording credentials. The Track Pad is in the companion; its delivery to WoW is still unverified. Check the original controller keyboard shortcuts the same way.
3. Enter the world and correlate physical input with `padmap`, `barcmd`, `facecast`, and `holdcast` records. Gaming Mode controller focus now reserves **Start** and **Select**. Confirm that route, and hold-to-cast, on the Thor. Do not treat focus routing as unimplemented.
4. Reproduce Android's independent game render size. Capture matching Android and Armada states before claiming visual parity.
