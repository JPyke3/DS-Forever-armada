# Use the controller and keyboard

The companion previews WoW controller layers. On Thor it also offers a sign-in keyboard and routes supported input to the running client.

## Sub-features

- `input-layers` previews the **Base**, **ZL**, **ZR**, and **ZL + ZR** controller layers.
- `input-keyboard` opens the lower-screen keyboard and closes it by touch or the back action.
- `input-game` routes the physical controller and supported companion taps to the game.

## How to get to it (user POV)

- In-world, select **Controller** in the bottom strip.
- At the waiting screen, select **Keyboard**. Use the close button or the controller back action.
- In a launcher-owned world session with the helper installed, open **Settings** for **Show player frame**, **Hide player frame**, **Show target frame**, and **Hide target frame**.

## Verify controller and keyboard input

- **Preview the layers.** Start `session companion` and replay the [world fixture](companion-dashboard.md#replay-the-game-log). Open **Controller**. Capture **Interact** on the Base layer and **Heal** on the ZL layer. Check the unassigned ZR and ZL + ZR layers.
- **Keyboard layout.** Start a fresh companion session and select **Keyboard**. Capture the layout and close it with `Escape`.
- **Keyboard delivery.** On Thor, open **Keyboard** while WoW is waiting at a blank sign-in form. Type test letters and symbols, use Shift and Backspace, then clear the test text. Confirm that only the intended game field changed. Keep real credentials out of screenshots and transcripts.
- **Physical controller and taps.** On Thor, enter the world and exercise buttons and axes. Compare game and companion responses with the associated `padmap`, `barcmd`, `facecast`, and `holdcast` records. While out of combat with a target selected, use the four frame controls in **Settings** and observe the intended frames show or hide. Switch focus between displays and verify held input releases.

## Gotchas

- A synthetic log provides controller preview data. It cannot show whether the game received a key or a tap.
- A live tap journey needs a launcher-owned session, fresh WCB1 geometry from the current session, a verified game window, and the packaged helper. Match each frame change to `hub.rx.last` and `hub.sw` in the game log. Capture any refusal and its missing prerequisite.
