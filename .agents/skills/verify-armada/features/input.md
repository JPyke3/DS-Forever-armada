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

## Desktop fixture and Thor

- **GTK layer preview.** Start `session companion`, run Doctor, and copy `.agents/skills/verify-armada/fixtures/world.log` to `"$ARMADA_GAME_FLAVOR/Logs/General.log"`. Run `armada-ui click button Controller`. On **Base**, select the button **X: Interact** before checking the **Interact** detail. Run `armada-ui click 'toggle button' ZL`, then select **D-pad Up: Heal** before checking **Heal**. Capture each layer. In **ZR** and **ZL + ZR**, look for **Assignment data unavailable** on an empty slot.
- **GTK keyboard.** In a fresh companion session, run Doctor and `armada-ui click button Keyboard`. In a source tree without `armada/touch/post.exe`, capture the label `This build does not include the WoW keyboard transport.` If the helper is built, capture the drawn keyboard, test its layout and focus with the arrow keys, and close with `Escape`.
- **Iced preview and keyboard.** Use the [Iced driver](../SKILL.md#iced-with-xdotool) in `session companion`. Open **Keyboard** at the waiting screen and capture the status or keycaps. Press `Escape` to close it. Replay the fixture and open **Controller** from the bottom strip. The button reads **Pad** without game art. In **Live preview**, check **Interact** on **Base** and **Heal** on **ZL**. Check **No assignments for this layer.** on **ZR** and **ZL + ZR**.
- **Keyboard delivery.** On Thor, open **Keyboard** while WoW is waiting at a blank sign-in form. Type test letters and symbols, use Shift and Backspace, then clear the test text. Confirm that only the intended game field changed. Use touch on the fullscreen Wayland companion. Switch to **Windowed** to exercise controller navigation and Back because the Layer Shell window gives keyboard focus to the game. Keep real credentials out of screenshots and transcripts.
- **Physical controller and taps.** On Thor, enter the world and exercise buttons and axes. Compare game and companion responses with the associated `padmap`, `barcmd`, `facecast`, and `holdcast` records. While out of combat with a target selected, use the four frame controls in **Settings** and observe the intended frames show or hide. Switch focus between displays and verify held input releases.

## Gotchas

- For offline keyboard layout coverage, build the real helper with `bash armada/touch/build-post.sh "$PWD/armada/touch/post.exe"` before launching. Use a disposable source checkout or remove the generated file after the journey.
- A synthetic log provides controller preview data. It cannot show whether the game received a key or a tap. The keyboard is custom drawn and its keycaps have no individual AT-SPI nodes.
- A live tap journey needs a launcher-owned session, fresh WCB1 geometry from the current session, a verified game window, and the packaged helper. Match each frame change to `hub.rx.last` and `hub.sw` in the game log. Capture any refusal and its missing prerequisite.
