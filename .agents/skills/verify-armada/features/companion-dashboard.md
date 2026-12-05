# Read the companion dashboard

The companion shows a waiting screen before game data arrives. The dashboard and its rooms update as the WoW add-ons write `Logs/General.log`.

## Sub-features

- `dashboard-wait` opens **Menu** and returns to the waiting screen.
- `dashboard-world` shows location, party, chat, and the focused quest after receiving game data.
- `dashboard-rooms` opens character, bags, quests, and the other rooms from the bottom strip.
- `dashboard-logout` clears the world view when the log reports logout.

## How to get to it (user POV)

- Open the companion with the launcher during play or use the AppImage's `--companion-only GAME_FLAVOR` mode.
- Select **Menu** before entering the world. In-world, use **Settings** in the bottom strip.
- Open **Map** from its strip icon or the zone button. Open **Chat** from its dashboard button. Use `Alt+Right` for Map, `Alt+Left` for Chat, and `Alt+Down` for Home.
- Use a room icon to open its view. Use **Back to Home**, **Home**, or `Esc` to return. Selecting the active room icon also returns home.

## Driving it with AT-SPI

Run the following from the fork root. The fixture starts a disposable log session with a character, map, chat, party, quest, bag item, and controller layers.

```bash
.agents/skills/verify-armada/scripts/session companion bash -e <<'RUN'
armada-ui doctor
armada-ui expect label 'Waiting for the world.'
armada-ui snapshot 01-waiting
armada-ui click button Menu
armada-ui expect label 'Waiting for WoW to create General.log'
armada-ui snapshot 02-menu
armada-ui click button 'Back to Home'
armada-ui expect label 'Waiting for the world.'

log="$ARMADA_GAME_FLAVOR/Logs/General.log"
cp .agents/skills/verify-armada/fixtures/world.log "$log"
cp "$log" "$ARMADA_EVIDENCE/General.log"
echo 'Wrote world fixture to Logs/General.log' >> "$ARMADA_EVIDENCE/actions.log"
armada-ui expect button 'Raven Hill'
armada-ui expect label 'Duskwood · Raven Hill · 25.0%, 60.0%'
armada-ui expect label Trailkeeper
armada-ui expect label 'Meet at the inn'
armada-ui snapshot 03-world

armada-ui click button Character
armada-ui expect label Proofrunner
armada-ui snapshot 04-character
armada-ui click button 'Back to Home'
armada-ui click button Bags
armada-ui expect button 'Linen Cloth'
armada-ui snapshot 05-bags
armada-ui click button 'Back to Home'
armada-ui click button Quests
armada-ui expect label 'Deliver the Letter'
armada-ui snapshot 06-quests

printf '%s\n' '[N][Lua] WCB1|6|1/1|{"type":"bye"}' | tee -a "$log" >> "$ARMADA_EVIDENCE/General.log"
echo 'Appended logout to Logs/General.log' >> "$ARMADA_EVIDENCE/actions.log"
armada-ui expect label 'Waiting for the world.'
armada-ui absent button Character
armada-ui click button Menu
armada-ui expect label 'Logged out. Waiting for a character.'
armada-ui snapshot 07-logout
RUN
```

- **Map and Chat.** Before logout, return to Home and activate `armada-ui click button Map` or `armada-ui click button 'Open full map'`. The location stays visible and the chat pane closes. On Home, click `armada-ui click button Chat`. The chat message stays visible and the map pane closes. For shortcut coverage, use `xdotool search --onlyvisible --name '^DS Forever Companion$' windowfocus key alt+Right` and repeat with `alt+Left`, `alt+Down`, or `Escape`. Capture the resulting panes.
- **Other rooms.** Use `armada-ui click button` with `Spellbook`, `Talents`, `Professions`, `Group Finder`, `Social`, or `Macros`. Replay the corresponding WoW Companion messages and assert actual rows before reporting the room verified. Use **Back to Home** after each room.

## Gotchas

- The fixture has no Blizzard terrain art or spell, talent, profession, group finder, social, or macro records. A populated room journey needs those input records. A room title or empty state alone does not prove it renders data.
- The Xvfb run exercises the real log parser and GTK views with synthetic records. Real add-on output, timing, and art from the installed client need a live run.
