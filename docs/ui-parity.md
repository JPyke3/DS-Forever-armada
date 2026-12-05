# UI parity for a stable release

The Armada preview installs and launches the client and shows a read-only companion. Do not mark a release stable until the Thor can complete the following flows with the same controls and information as DS Forever for Android.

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

Use one folder per capture, with `top.png` and `bottom.png` in each. Compare an Armada capture against its upstream counterpart:

```sh
armada/compare-screens.sh /path/to/android/home /path/to/armada/home
```

The Android screenshot set has not been captured for this port. Do not use the GTK preview as a reference. Check touch, controller focus, and transitions on the physical Thor as a separate gate. A fixture or login-screen screenshot is not evidence of gameplay parity.
