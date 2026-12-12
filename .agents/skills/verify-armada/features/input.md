# Use the controller and keyboard

The companion previews WoW controller layers. On Thor it also offers a sign-in keyboard and routes supported input to the running client.

## Sub-features

- `input-layers` previews the **Base**, **ZL**, **ZR**, and **ZL + ZR** controller layers.
- `input-wheel` opens the pause wheel and its Track Pad, keyboard, emote, and sit actions.
- `input-keyboard` opens the lower-screen keyboard and closes it by touch or the back action.
- `input-game` routes the physical controller and supported companion taps to the game, including spellbook binding and WoW's menu.

## How to get to it (user POV)

- In-world, select **Controller** in the bottom strip. The room title is **Controller**.
- On the dashboard, select **Home** to open the pause wheel, titled **Main Menu**. The default page includes **Character**, **Professions**, **Bags**, **Spellbook**, **Game Menu**, **Chat**, **Quest & Maps**, and **Talents**. The footer has **Emotes**, **Track Pad**, **Keyboard**, and **Sit / Stand**. The corners are power, edit home, and display switch.
- At the waiting screen, select **Keyboard**. Use **Close keyboard** or `Escape`.
- In **Spellbook**, a bindable spell offers **Bind**. The dialog heading is **Bind** and the spell name, with no middle dot. The tabs are **Out of combat** and **In combat**, plus **Tap to cast** and **Tap to cast in combat** when WoW reports a cast bar. When the packaged spellbook reports wings, the dialog draws the four controller wings and says **Tap a slot or press a button. Hold to assign its alternate.**, **D-pad on left    /    Face on right**, and **H   Hold      2×   Double tap**. The Controller room's own bind heading still uses a middle dot (**Bind ·** the target). Live spell records are required before this dialog exists.
- In a launcher-owned world session, **Settings → Top screen → Game windows** has **Player frame** and **Target frame**, each with **Hide** and **Show**. **Settings → General** offers **Open WoW Menu** and **Exit Game…**.

## Desktop fixture and Thor

- **Controller preview and keyboard.** Use the [window driver](../SKILL.md#drive) in `session companion`. Open **Keyboard** at the waiting screen. Without `touch/post.exe`, the status is **This build does not include the WoW keyboard transport.** and the keycaps stay hidden. Press `Escape` and confirm the keyboard closes. Replay the fixture and open **Controller** from the bottom strip. In **Live preview**, check **Interact** on **Base** and **Heal** on **ZL**. Check **No assignments for this layer.** on **ZR** and **ZL + ZR**. **Out of combat** shows **Waiting for controller data** for this fixture. On the dashboard, the base HUD labels the interact slot **Interact** when game art is absent.
- **Pause wheel.** From the dashboard, select **Home**. Capture **Main Menu**, the footer labels, and **Display switch unavailable** on one display. Open **Track Pad** and capture **Close Track Pad**. Without `touch/post.exe` the status is **This build does not include the WoW Track Pad transport.**
- **Keyboard delivery.** On Thor, open **Keyboard** while WoW is waiting at a blank sign-in form. Type test letters and symbols. Tap **Shift** once for a single capital, or hold **Shift** to keep capitals until you release it. Hold a letter (about 350 ms) to offer its accents, then pick one. A second tap of the same key within 500 ms is dropped, so a double tap does not post two keys. Use Backspace and clear the test text. Confirm that only the intended game field changed. The waiting-screen keyboard hides its keycaps until `touch/post.exe` is present, so the Xvfb session without that helper cannot show Shift, accents, or the lockout. Use touch on the fullscreen Wayland companion. Switch to **Windowed** to exercise controller navigation and Back. Keep real credentials out of screenshots and transcripts.
- **Physical controller and taps.** On Thor, enter the world and exercise buttons and axes. Compare game and companion responses with the associated `padmap`, `barcmd`, `facecast`, and `holdcast` records. Press **Start** while WoW has focus and you are out of combat to open the pause wheel. The default **Pick** is **Release**: aim at a slice and let the stick return to center. **B** or **Start** returns the controller to WoW. To select with **A**, open **Settings → Controller**, the **Pause menu · F6** card, and set **Pick** to **A** (**Release** is the other choice). A local trigger change switches the dashboard HUD among **Base**, **ZL**, **ZR**, and **ZL + ZR** without a new log line. While out of combat with a target selected, use **Player frame** and **Target frame** **Hide** and **Show** under **Settings → Top screen → Game windows** and observe the intended frames. Use **Open WoW Menu** and **Exit Game…** only on a disposable session. **Bind** in **Spellbook** needs live spell records from that session. After the game reports a ground-target aim for a slot, the next tap of that same slot places the spell; a different slot still uses its normal cast cell. Seeing that placement needs the live game. `touch_cast_places_once_at_the_reported_park_point` covers the posted cell. Switch focus between displays and verify held input releases. On two X11 outputs, the pause wheel's display switch moves the companion between the upper overlay and the lower display. It stays unavailable in Gaming Mode and on a single display.
- **Face labels and launcher gamepads.** On Thor the companion's default face order is Nintendo (**Y**, **X**, **A**, **B**, with jump on the south button and back on the east). **Settings → Controller → ABXY location** offers **Automatic**, **Nintendo**, and **Xbox**. **Button glyphs** offers **Automatic**, **Nintendo**, **Xbox**, and **PlayStation**. Those cards say they apply to the companion preview. An Xvfb session is not a Thor, so **Automatic** there uses Xbox order until you select **Nintendo**. **Cooldown numbers** on the same screen shows time left on controller and tap-to-cast buttons when **On**. Outside Steam, the launcher opens a Linux gamepad when one is present. Steam Gaming Mode uses Steam Input instead. The Xvfb launcher still draws contextual hints such as **Navigate**, **A Select**, and **B Cancel** or **B Back**. It does not show a real gamepad or Steam Input. In a launcher-owned session the same **Controller** tab has **Tooltip at the reticle** (**On** / **Off**), applied on the next game start. Standalone mode says **Set up this game in the Armada launcher first.**

## Gotchas

- For offline keyboard layout coverage, build the real helper with `bash armada/touch/build-post.sh "$PWD/armada/touch/post.exe"` before launching. Use a disposable source checkout or remove the generated file after the journey.
- A synthetic log provides controller preview data. It cannot show whether the game received a key or a tap.
- A live tap journey needs a launcher-owned session, fresh WCB1 geometry from the current session, a verified game window, and the packaged helper. Match each frame change to `hub.rx.last` and `hub.sw` in the game log. Capture any refusal and its missing prerequisite.

## Target and player menus

Replay the [world fixture](companion-dashboard.md#replay-the-game-log) in a standalone companion session.
Append one line at a time from `fixtures/context.log` to the same log.

1. Append line 1. Check that **Trailkeeper-Hills** has seven available actions and **More**.
   Select **Raid Target Icon**. Check the mark on **Circle**. Press Escape to return.
2. Open **More**. Select **Trade** and check for **Out of range**.
   Choose **Uninvite**. Check the name and question. Select **No** to return to **More**.
3. Press Escape. Select **Promote to Party Leader**. Append line 2 while the question is open.
   The dashboard should replace the question. The follow-up read must leave the wheel closed.
4. Append line 3. Choose **Reset all instances** and press Enter to confirm.
   Check the inspection notice. Press Escape to return home.
5. Append line 4. Check the **Party** wheel and close it. Select **Home** and check the Pause wheel.

The standalone companion can inspect the menus. Run `luajit armada/tests/context-wheel.lua` from the repository root to check simulated movement, controller capture, and secure actions.

## Interrupt Hold to Talk with a game dialog

Use a disposable companion session with a fake `pw-record` that writes its PID and waits, a fake `whisper-cli` that records any invocation, and an empty local model file. Verify both executable paths before pressing the button.

1. Load `world.log`, open Chat with `Alt+Left` and hold **Hold to Talk**. Confirm the fake recorder started.
2. While still holding, append a fresh WCB1 record with the following payload.

   ```json
   {"type":"dialogs","dv":"d37","mode":true,"touch":true,"list":[{"i":1,"focus":true,"padAB":true,"which":"RESURRECT","text":"Trailkeeper wants to resurrect you.","buttons":[{"k":1,"key":"PAD1","label":"Accept","on":true},{"k":2,"key":"PAD2","label":"Decline","on":true}],"cells":{"b1":0,"b2":1}}]}
   ```

3. Check that the recorder exits when the dialog appears. Release the button. The dialog must remain unanswered.
4. Append a new `dialogs` record with an empty `list`. Chat should show **Recording cancelled.** with the draft unchanged. The recognizer must never have run.
