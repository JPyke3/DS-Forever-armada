# Use the controller and keyboard

The companion previews WoW controller layers. On Thor it also offers a sign-in keyboard and routes supported input to the running client.

## Sub-features

- `input-layers` previews the **Base**, **ZL**, **ZR**, and **ZL + ZR** controller layers.
- `input-keyboard` opens the lower-screen keyboard and closes it by touch or the back action.
- `input-game` routes the physical controller and supported companion taps to the game.

## How to get to it (user POV)

- In-world, select **Controller** in the bottom strip.
- At the waiting screen, select **Keyboard**. Use the close button or the controller back action.
- In a launcher-owned world session with the helper installed, open **Settings**, then **Top screen**. **Player frame** and **Target frame** each have **Hide** and **Show**.

## Desktop fixture and Thor

- **Controller preview and keyboard.** Use the [window driver](../SKILL.md#drive) in `session companion`. Open **Keyboard** at the waiting screen. Without `armada/touch/post.exe`, the status is **This build does not include the WoW keyboard transport.** After `bash armada/touch/build-post.sh "$PWD/armada/touch/post.exe"`, the status is **Start WoW from DS Forever to send keys to the game.** and the keycaps are drawn. Press `Escape` to close it. Replay the fixture and open **Controller** from the bottom strip. Without kit art the button is a controller glyph and its tooltip reads **Controller**. In **Live preview**, check **Interact** on **Base** and **Heal** on **ZL**. Check **No assignments for this layer.** on **ZR** and **ZL + ZR**.
- **Keyboard delivery.** On Thor, open **Keyboard** while WoW is waiting at a blank sign-in form. Type test letters and symbols, use Shift and Backspace, then clear the test text. Confirm that only the intended game field changed. Use touch on the fullscreen Wayland companion. Switch to **Windowed** to exercise controller navigation and Back. Keep real credentials out of screenshots and transcripts.
- **Physical controller and taps.** On Thor, enter the world and exercise buttons and axes. Compare game and companion responses with the associated `padmap`, `barcmd`, `facecast`, and `holdcast` records. While out of combat with a target selected, use **Hide** and **Show** on **Player frame** and **Target frame** under **Settings**, **Top screen**, and observe the intended frames show or hide. A launcher-owned session can take the gamepad from WoW for the pause wheel and room controls, then return it. The [Gaming Mode section](../../../../README.md#play-from-steam-gaming-mode) names the Start, D-pad, bumper, A, and B controls for that handoff. Switch focus between displays and verify held input releases. The desktop fixture does not relay a physical controller.

## Gotchas

- For offline keyboard layout coverage, build the real helper with `bash armada/touch/build-post.sh "$PWD/armada/touch/post.exe"` before launching. Use a disposable source checkout or remove the generated file after the journey.
- A synthetic log provides controller preview data. It cannot show whether the game received a key or a tap.
- A live tap journey needs a launcher-owned session, fresh WCB1 geometry from the current session, a verified game window, and the packaged helper. Match each frame change to `hub.rx.last` and `hub.sw` in the game log. Capture any refusal and its missing prerequisite.
