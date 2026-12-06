# Read the companion dashboard

The companion shows a waiting screen before game data arrives. The dashboard and its rooms update as the WoW add-ons write `Logs/General.log`.

## Sub-features

- `dashboard-wait` opens **Menu** and returns to the waiting screen.
- `dashboard-world` shows location, party, chat, and the focused quest after receiving game data.
- `dashboard-rooms` opens rooms from the bottom strip and Calendar from the map header.
- `dashboard-logout` clears the world view when the log reports logout.

## How to get to it (user POV)

- Open the companion with the launcher during play or use the AppImage's `--companion-only GAME_FLAVOR` mode.
- Select **Menu** before entering the world. In-world, use **Settings** in the bottom strip.
- Open **Map** from its strip icon or the zone button. Open **Calendar** beside the zone button and **Chat** from its dashboard button. Use `Alt+Right` for Map, `Alt+Left` for Chat, and `Alt+Down` for Home.
- Use **Back to Home**, **Home**, or `Esc` to return. Selecting the active room icon also returns home. In a bag inspection or a Calendar event, the first `Esc` closes the detail view. On the dashboard, **Home** opens a radial room menu in GTK or a room grid in Iced.

## Driving it with AT-SPI

Run the following from the fork root. The disposable log contains a character, map, chat, party, quest, bag item, calendar event, and controller layers.

```bash
.agents/skills/verify-armada/scripts/session companion bash -e <<'RUN'
armada-ui doctor
armada-ui expect label 'Waiting for the world.'
armada-ui snapshot 01-waiting
armada-ui click button Menu
armada-ui expect label 'Waiting for WoW to create General.log'
armada-ui snapshot 02-menu
armada-ui click button 'Back to Home'
armada-ui expect button Menu
armada-ui absent button 'Close Menu'

log="$ARMADA_GAME_FLAVOR/Logs/General.log"
cp .agents/skills/verify-armada/fixtures/world.log "$log"
cp "$log" "$ARMADA_EVIDENCE/General.log"
echo 'Wrote world fixture to Logs/General.log' >> "$ARMADA_EVIDENCE/actions.log"
armada-ui expect button 'Raven Hill'
armada-ui expect label 'Duskwood · Raven Hill · 25.0%, 60.0%'
armada-ui expect label Trailkeeper
armada-ui expect label 'Meet at the inn'
armada-ui expect label '!   Deliver the Letter'
armada-ui snapshot 03-world

armada-ui click button Character
armada-ui expect label Proofrunner
armada-ui snapshot 04-character
armada-ui click button 'Back to Home'
armada-ui click button Bags
armada-ui expect button 'Linen Cloth'
armada-ui click button 'Linen Cloth'
armada-ui expect label 'Stack of 7'
armada-ui snapshot 05-bags
armada-ui click button 'Back to Home'
armada-ui click button Quests
armada-ui expect label 'Deliver the Letter'
armada-ui expect label 'Letter delivered · 0/1'
armada-ui snapshot 06-quests
armada-ui click button 'Back to Home'
armada-ui click button Calendar
armada-ui expect label 'December 2026'
armada-ui click button 'Patrol briefing'
armada-ui expect label 'Meet by the watchtower.'
armada-ui snapshot 07-calendar

printf '%s\n' '[N][Lua] WCB1|7|1/1|{"type":"bye"}' | tee -a "$log" >> "$ARMADA_EVIDENCE/General.log"
echo 'Appended logout to Logs/General.log' >> "$ARMADA_EVIDENCE/actions.log"
armada-ui expect label 'Waiting for the world.'
armada-ui absent button Character
armada-ui click button Menu
armada-ui expect label 'Logged out. Waiting for a character.'
armada-ui snapshot 08-logout
RUN
```

- **Map and Chat.** Before logout, return to Home and activate `armada-ui click button Map` or `armada-ui click button 'Open full map'`. The location stays visible and the chat pane closes. On Home, click `armada-ui click button Chat`. The chat message stays visible and the map pane closes. For shortcut coverage, use `xdotool search --onlyvisible --name '^DS Forever Companion$' windowfocus key alt+Right` and repeat with `alt+Left`, `alt+Down`, or `Escape`. Capture the resulting panes.
- **Other rooms.** Use `armada-ui click button` with `Spellbook`, `Talents`, `Professions`, `Group Finder`, `Social`, or `Macros`. Replay the corresponding WoW Companion messages and assert actual rows before reporting the room verified. Use **Back to Home** after each room.

## Driving it with Iced

Use the [Iced driver](../SKILL.md#iced-with-xdotool) in `session companion`. Open **Menu** from the waiting screen and check the log status. Return Home and copy the log as shown above. Capture Raven Hill, Trailkeeper, and the fixture chat and quest on the dashboard. Open **Bags**, select **Linen Cloth**, and capture the stack count. Open **Calendar** using **Cal.** beside the zone button and choose **Patrol briefing** to see the event details. Press `Escape` to return to the event list. Append the same logout record. Check that the companion returns to the waiting screen and that the in-world room icons are gone.

## Gotchas

- The fixture has no Blizzard terrain art or spell, talent, profession, group finder, social, or macro records. A populated room journey needs those input records. A room title or empty state alone does not prove it renders data.
- The Xvfb sessions exercise the real log parser and companion views with synthetic records. Real add-on output, timing, and art from the installed client need a live run.
