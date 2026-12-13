# UI parity for a stable release

Respec starts the client and runs the companion on Armada Linux. Do not mark a release stable until the Thor can complete the following flows with the same controls and information as DS Forever for Android.

| Flow | Required behavior | Upstream reference |
| --- | --- | --- |
| First launch | Offer a new download or existing installation. Show progress, failures, and retry. Check and update the game independently of the app. | `WoWForeverScreen.kt`, `SetupFlow.kt`, `WowClientDownloader.kt` |
| Local play | Put the game on the main display and the companion on the other display. Preserve gamepad inputs, screen switching, and the keyboard flow. Support the single-display layout. | `CompanionHost.kt`, `SinglePlayLayout.kt` |
| Game dashboard | Match the home and in-game layouts. Show live party, character, spells, bags, and quests. Show maps and cast state using art generated from the player’s own client. | `CompanionHost.kt`, `PartyModel.kt`, `ArtHarvest.kt`, `MapHarvestSteps.kt` |
| Touch actions | Route companion taps to the correct in-game actions. Test tap targeting, controller focus, and input release when switching screens. | `TapShape.kt`, `TapPad.lua`, `PadMap.lua` |
| Settings | Expose region, graphics, controller, and add-on choices. Keep the player’s settings on relaunch. Test login recovery and authenticator prompts without collecting credentials in diagnostics. | `GameConfigWtf.kt`, `GameRegion.kt`, `HomeLoginStore.kt`, `ThirdPartyAddons.kt` |

## Visual reference

Use the [original DS Forever revision](https://github.com/Jreese702/DS-Forever/tree/91c027c060e8e23276e984baf8b90d6b9f2d8442) and its matching Android build as the reference. Do not restore the Android build to this fork. Port DS Forever’s dark stone panels, bronze borders, gold text and focus treatment, art, and top and bottom screen composition. A Linux theme applied to generic controls is not a match. The upstream `Theme.kt`, `HomeStone.kt`, and `FrameGen.kt` define the shared appearance. `HomeRoot.kt`, `HomeLayout.kt`, `SetupPanel.kt`, and `HomeRadialView.kt` define how the elements fit and respond to input. Reuse DS-owned art; generate game-derived art from the player’s installation, as upstream does.

Capture both displays from the upstream Android build at native resolution. Capture the same states on Armada with the same account-independent fixture, text scale, and input focus. Keep the reference PNGs unchanged and outside the repository if they contain Blizzard art.

| Capture folder | States to capture |
| --- | --- |
| `setup` | First open with no game, download progress, and a failure with retry |
| `home` | Ready to launch, focus on the main action, and settings open |
| `play` | Character in-world, controller focus, and bottom screen with the dashboard open |
| `interact` | Quest, bags, spell, and map views with representative data |

Use one folder per capture, with `top.png` and `bottom.png` in each. Compare a Respec capture against its upstream counterpart:

```sh
armada/compare-screens.sh /path/to/android/home /path/to/armada/home
```

The matched Android screenshot set has not been captured for this port. Public upstream screenshots can guide the port but do not replace matched captures.

## Current Thor checkpoint

The candidate reached the official WoW Forever sign-in form on the upper display with its illustrated companion on the lower display. The test used the cached game install and the [Proton 11.0-2e compatibility build](https://github.com/aanze/wow-arm64-armada/releases/tag/proton-11.0-2e-arm64-fix-1), pure ARM64 DXVK and vkd3d from Steam’s Proton Experimental, and the [patched Turnip driver](https://github.com/aanze/wow-arm64-armada/releases/tag/turnip-e54926ad1a-1). The test kept this stack in a private directory and did not change system Proton or Mesa. Steam’s stock ARM64 Experimental build hit a Windows exception after Direct3D initialized and did not reach sign-in.

Install the runtime separately using the linked project’s instructions. Apply its pure ARM64 graphics DLL step to the patched Proton directory. The launcher prefers `proton-11.0-2e-arm64-fix` when it is installed in Steam’s `compatibilitytools.d` directory. If you install the runtime elsewhere, set `DSF_PROTON` to its directory. To reproduce the tested graphics setup, point both `VK_DRIVER_FILES` and `VK_ICD_FILENAMES` to the patched Turnip JSON file before launching the AppImage.

## Input and layout gates

- **Keyboard.** Port the custom `ChatKeyboard` and `ChatKeys` sign-in layout from Android’s `StreamSignIn.kt`. Linux uses this layout for the companion’s Keyboard button and posts one key message at a time to the selected WoW window. Acceptance by the live game is unverified. Android uses its system keyboard for the separate native authenticator path. Compare letters, symbols, shift, touch, controller navigation and close behavior. Then verify text editing in WoW without recording credentials.
- **Controller.** The APK and AppImage carry the same `PadMap.lua` and add-on manifest. Android routes hardware through `WinHandler` and `evshim` to a virtual Xbox controller. That transport does not replace the bindings in `PadMap.lua`. On Thor, verify button and axis input reaches WoW, then verify live `padmap`, `barcmd`, `facecast` and `holdcast` events and the matching game or companion response. Controller enumeration alone is not a pass. Home stays on the map, and spell wings stay visible across rooms. **Start** opens a ring whose pages are **World**, **Essentials**, and **Tools**. Face prompts follow the physical button layout. Dual-screen Gaming Mode reserves **Start** and **Select**, including in combat, unless `DSF_CONTROLLER_FOCUS=0` is set. That mode shows a blue halo on the lower screen and a down arrow on the upper screen. A spell binding is reviewed before **Save**; **Save** is the action that sends the binding to WoW.
- **Scale.** `RenderSize.kt` defaults to a 1280×720 game render size, independent of `gxWindowedResolution`. Do not substitute a fixed `uiScale` for that behavior. Record the game’s render size and `TapPad` geometry alongside the matched top and bottom screenshots.

Before release, confirm account sign-in and world entry with the player operating their own Battle.net account. Verify a clean setup can select a compatible runtime without a manual override. Check live WCB1 data, touch actions, controller focus and display transitions on the physical Thor. The room, map and input fixtures are development checks, not gameplay evidence.
