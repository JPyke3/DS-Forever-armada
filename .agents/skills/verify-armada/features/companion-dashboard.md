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
- Use **Back to Home**, **Home**, or `Esc` to return. Selecting the active room icon also returns home. In a bag inspection or a Calendar event, the first `Esc` closes the detail view. On the dashboard, **Home** opens the radial room menu.

## Replay the game log

1. Start a `session companion` from the fork root. Run `armada-ui doctor` and capture **Waiting for the world.** Open **Menu**, check **Game connection**, then select **Back to Home**.
2. Copy the world fixture into the companion's log directory.

   ```bash
   log="$ARMADA_GAME_FLAVOR/Logs/General.log"
   cp .agents/skills/verify-armada/fixtures/world.log "$log"
   ```

3. Wait for the next log poll, then capture the dashboard with Raven Hill, Trailkeeper, the chat message, and **Deliver the Letter**. A capture in the same instant as the copy can still show the waiting screen. Open **Map** and **Chat** and check the fixture location and chat message in their rooms.
4. Open **Character** and check for Proofrunner. Open **Bags** and inspect Linen Cloth. Open **Quests** and check **Deliver the Letter**. Open **Calendar** using the button beside the zone and select **Patrol briefing**. Capture the room and detail states before returning home.
5. Append the logout record.

   ```bash
   printf '%s\n' '[N][Lua] WCB1|7|1/1|{"type":"bye"}' >> "$log"
   cp "$log" "$ARMADA_EVIDENCE/General.log"
   ```

6. Capture **Waiting for the world.** Open **Menu**, check the logged-out status, then select **Close companion** and check that the process exits.

To check other rooms, replay records for the room and capture the populated rows. Use **Back to Home** after each room.

## Gotchas

- The fixture has no Blizzard terrain art or spell, talent, profession, group finder, social, or macro records. A populated room journey needs those input records. A room title or empty state alone does not prove it renders data.
- The companion polls the log about every 150 ms. After an idle poll, a same-size rewrite is ignored until the file timestamp changes or about 2 seconds pass. Copying the fixture and appending the logout line both change the file size, so those steps are visible on the next poll.
- The Xvfb run exercises the real log parser and Iced views with synthetic records. Real add-on output, timing, and art from the installed client need a live run.
