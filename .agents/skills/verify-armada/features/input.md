# Use the controller and keyboard

The companion previews WoW controller layers. On Thor it also offers a sign-in keyboard and routes supported input to the running client.

## Sub-features

- `input-layers` previews the **Base**, **ZL**, **ZR**, and **ZL + ZR** controller layers.
- `input-wheel` opens the Start ring and its Track Pad, keyboard, emote, and sit actions.
- `input-keyboard` opens the lower-screen keyboard and closes it by touch or the back action.
- `input-game` routes the physical controller and supported companion taps to the game, including spell binding review before Save, Thor controller focus, and WoW's menu.

## How to get to it (user POV)

- In-world, open the Start ring and move one page right from **Essentials** to **Tools**, then select **Controller**. The room title is **Controller**.
- On Home, the control labeled **HOME** reads **Select · Browse** and returns to the last room. **Start** on the map, or F6, opens the ring. The hub title is the page name, not **Main Menu**. The default page is **Essentials** and includes **Character**, **Professions**, **Bags**, **Spellbook**, **Game Menu**, **Chat**, **Quest & Maps**, and **Talents**. One page left is **World**. One page right is **Tools**. The footer labels are **Emotes**, **Trackpad**, **Keyboard**, and **Sit / Stand**. The opened Track Pad surface is titled **Track Pad**. The corners are power, edit home, and **Screen**. On one display, **Screen** is muted. It does not show **Display switch unavailable**.
- Spell wings stay visible on Home and in rooms. With Nintendo glyphs and no Steam face swap, the prompts between the wings read **B Inspect** and **A Home**. Xbox letters swap those two. Holding a shoulder labels the wing **Friendly Targeting**, **Hostile Targeting**, or **Shortcuts**.
- At the waiting screen, select **Keyboard**. Use **Close keyboard** or `Escape`.
- In **Spellbook**, a bindable spell offers **Bind**. The picker title is **Bind** plus the spell name, with no middle dot. It offers **Out of combat**, **In combat**, and **Tap to cast** or **Tap to cast in combat** when WoW reports those bars. Choosing a slot opens a review titled **Bind {name}?**, **Replace {name}?**, or **Remove {name}?** with **Back** and **Save**. The review does not click the spell. **Save** sends one TapPad command and waits until WoW confirms it.
- In a launcher-owned world session, **Settings → Top screen → Game windows** has **Player frame** and **Target frame**, each with **Hide** and **Show**. **Settings → General** offers **Open WoW Menu** and **Exit Game…**.
- Dual-screen Gaming Mode enables experimental controller focus unless the shortcut's launch options set `DSF_CONTROLLER_FOCUS=0`. Respec reserves **Start** and **Select** for the whole session, including in combat. A blue halo surrounds the lower screen, and an arrow points down from the darkened edge of the upper screen. **Select** again returns control to WoW. Opening live bag actions does the same. Rumble is unavailable. With controller focus off, **Start** opens the ring only while WoW is out of combat, and entering combat returns the controller to WoW.

## Desktop fixture and Thor

- **Controller preview and keyboard.** Use the [window driver](../SKILL.md#drive) in `session companion`. Open **Keyboard** at the waiting screen. Without `touch/post.exe`, the status is **This build does not include the WoW keyboard transport.** and the keycaps stay hidden. Press `Escape` and confirm the keyboard closes. Replay the fixture, open the Start ring, move to **Tools**, and select **Controller**. In **Live preview**, check **Interact** on **Base** and **Heal** on **ZL**. Check **No assignments for this layer.** on **ZR** and **ZL + ZR**. **Out of combat** shows **Waiting for controller data** for this fixture. On the dashboard, the base HUD labels the interact slot **Interact** when game art is absent. Shoulder-hold labels need a held shoulder or a log that reports one. The world fixture does not.
- **Start ring.** From Home, select **Start** or press F6. Capture the hub title **Essentials**, the footer label **Trackpad**, and a muted **Screen** corner. Open **Trackpad** and capture **Close Track Pad**. Without `touch/post.exe` the status is **This build does not include the WoW Track Pad transport.**
- **Keyboard delivery.** On Thor, open **Keyboard** while WoW is waiting at a blank sign-in form. Type test letters and symbols, use Shift and Backspace, then clear the test text. Confirm that only the intended game field changed. Use touch on the fullscreen Wayland companion. Switch to **Windowed** to exercise controller navigation and Back. Keep real credentials out of screenshots and transcripts.
- **Physical controller and taps.** On Thor, enter the world and exercise buttons and axes. Compare game and companion responses with the associated `padmap`, `barcmd`, `facecast`, and `holdcast` records. With controller focus on, press **Start** during combat and out of combat and confirm the ring opens; press **Select** and confirm control returns to WoW, and check the lower-screen halo and the upper-screen arrow. With `DSF_CONTROLLER_FOCUS=0`, press **Start** only out of combat, and confirm combat returns the controller to WoW. While out of combat with a target selected, use **Player frame** and **Target frame** **Hide** and **Show** under **Settings → Top screen → Game windows** and observe the intended frames. Use **Open WoW Menu** and **Exit Game…** only on a disposable session. **Bind** in **Spellbook** needs live spell records from that session: confirm the review appears before **Save**, and that WoW receives the binding only after **Save**. Switch focus between displays and verify held input releases. On two X11 outputs, the ring's **Screen** corner moves the companion between the upper overlay and the lower display. It stays muted in Gaming Mode and on a single display.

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
