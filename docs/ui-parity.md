# UI parity for a stable release

The Armada preview installs and launches the client and shows a read-only companion. Do not mark a release stable until the Thor can complete the following flows with the same controls and information as DS Forever for Android.

| Flow | Required behavior | Upstream reference |
| --- | --- | --- |
| First launch | Offer a new download or existing installation. Show progress, failures, and retry. Check and update the game independently of the app. | `WoWForeverScreen.kt`, `SetupFlow.kt`, `WowClientDownloader.kt` |
| Local play | Put the game on the main display and the companion on the other display. Preserve gamepad inputs, screen switching, and the keyboard flow. Support the single-display layout. | `CompanionHost.kt`, `SinglePlayLayout.kt` |
| Game dashboard | Match the home and in-game layouts. Show live party, character, spells, bags, and quests. Show maps and cast state using art generated from the player’s own client. | `CompanionHost.kt`, `PartyModel.kt`, `ArtHarvest.kt`, `MapHarvestSteps.kt` |
| Touch actions | Route companion taps to the correct in-game actions. Test tap targeting, controller focus, and input release when switching screens. | `TapShape.kt`, `TapPad.lua`, `PadMap.lua` |
| Settings | Expose region, graphics, controller, and add-on choices. Keep the player’s settings on relaunch. Test login recovery and authenticator prompts without collecting credentials in diagnostics. | `GameConfigWtf.kt`, `GameRegion.kt`, `HomeLoginStore.kt`, `ThirdPartyAddons.kt` |

Use the [upstream revision](https://github.com/Jreese702/DS-Forever/tree/91c027c060e8e23276e984baf8b90d6b9f2d8442) for reference. Do not restore the Android build to this fork. Compare both Thor displays in the same game state. Check the screen transitions with touch and a controller on the physical device. A fixture or a login-screen screenshot is not evidence of gameplay parity.
