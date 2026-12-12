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
- Use **Back to Home**, **Home**, or `Esc` to return. Selecting the active room icon also returns home. In a bag inspection or a Calendar event, the first `Esc` closes the detail view. On the dashboard, **Home** opens the pause wheel. Its pages and corner actions are covered in [input](input.md).

## Replay the game log

1. Start a `session companion` from the fork root. Run `armada-ui doctor` and capture **Waiting for the world.** Open **Menu**, check **Game connection**, then select **Back to Home**.
2. Copy the world fixture into the companion's log directory.

   ```bash
   log="$ARMADA_GAME_FLAVOR/Logs/General.log"
   cp .agents/skills/verify-armada/fixtures/world.log "$log"
   ```

3. Capture the dashboard with Raven Hill, Trailkeeper, **Meet at the inn**, and **! Deliver the Letter**. The minimap shows **+** and **−** while the fixture has a position, and **Terrain unavailable** without client map tiles. Open **Map** and **Chat** and check the fixture location and chat message in their rooms.
4. Open **Character** and check for Proofrunner, level 22, Priest. **Capture preview** reports **Start WoW with Armada to capture a character preview.** when this session did not launch WoW. Open **Bags**, confirm **Inspect only. Start WoW with Armada to use bag controls.** appears in standalone mode, and inspect Linen Cloth; the detail shows **Stack of 7** (live bag actions appear when launched with Armada's game controls). Open **Quests** and check **Deliver the Letter**. Open **Calendar** using the button beside the zone and select **Patrol briefing**. Capture the room and detail states before returning home.
5. Check display scaling on the dashboard: run `armada-ui resize 1240 1080` (Thor lower `31:27`) and `armada-ui resize 1920 1080` (`16:9` upper/desktop), capturing each and confirming the HUD, party/chat/map panels, and bottom strip scale cleanly without clipping, then `armada-ui resize 760 662` to return to the windowed reference size.
6. Append the logout record.

   ```bash
   printf '%s\n' '[N][Lua] WCB1|7|1/1|{"type":"bye"}' >> "$log"
   cp "$log" "$ARMADA_EVIDENCE/General.log"
   ```

7. Capture **Waiting for the world.** Open **Menu**, check **Game connection** for **Logged out. Waiting for a character.**, then select **Close companion** and check that the process exits.

To check other rooms, replay records for the room and capture the populated rows. Use **Back to Home** after each room.

## Replay a dungeon

Use the synthetic CASC reader in a disposable copy of the release build. The wrapper writes a build marker inside the session so Armada can resolve the fixture maps.

```bash
(
    set -eu
    app=$(mktemp -d)
    trap 'rm -rf -- "$app"' EXIT
    cp armada/target/release/ds-forever-armada "$app/"
    ln -s "$PWD"/armada/{art,assets,thirdparty} "$app/"
    mkdir "$app/harvest"
    ln -s "$PWD/armada/harvest/kit.json" "$app/harvest/"
    ln -s "$PWD/.agents/skills/verify-armada/fixtures/dungeon-casc.py" "$app/harvest/dsf-casc-read"
    cat > "$app/launch" <<'EOF'
#!/usr/bin/env bash
set -eu
printf 'synthetic\n' > "$ARMADA_GAME_FLAVOR/../.build.info"
exec "$(dirname "$0")/ds-forever-armada" "$@"
EOF
    chmod 700 "$app/launch"
    ARMADA_BINARY="$app/launch" .agents/skills/verify-armada/scripts/session companion
)
```

1. Run `armada-ui doctor`, capture the waiting screen and copy the world fixture as above. Append the dungeon records with `cat .agents/skills/verify-armada/fixtures/dungeon.log >> "$log"`.
2. Check that **Test Keep** opens automatically. Select the checked pin for Rethilgore and look for **Moonstone Band**. Floor 3 has no tile data. On **Quests**, check that **Find the Silver Key** appears once with **Keeper's Torch**. Open **Quest log** and **Show on map** in turn. Each should return to the same quest list with `Esc`.
3. Open **All dungeons**. Check the credit and pins on **Old Capital**, **Ancient Hall**, **Marsh Dig** and **Sunken City**. Append `[N][Lua] WCB1|12|1/1|{"type":"dungeon","inst":0,"ev":"leave"}` as a new log line and check that Home returns.
4. Repeat from **Quests** and **Map** using their Journal buttons. A regular companion session without the synthetic reader can replay the same log to check the Journal and portrait fallback without the atlas.

## Gotchas

- The fixture has no Blizzard terrain art or spell, talent, profession, group finder, social, or macro records. Those rooms show **Waiting for this room's data from WoW.** A populated room journey needs those input records. A room title or empty state alone does not prove it renders data.
- Lists scroll from the keyboard in this session. Finger drag and fling are covered by `cargo test --locked --manifest-path armada/Cargo.toml --test touch_scroll` and still need a touch screen to see.
- The Xvfb run exercises the real log parser and Iced views with synthetic records. Real add-on output, timing, and art from the installed client need a live run.
- Copying or appending `General.log` changes the file size, so this replay does not exercise a same-size rewrite. The reader opens the log on every poll and compares the 64 bytes at the cursor, so that rewrite is visible on the next poll even when the timestamp does not move. `world::tests::idle_poll_reads_a_same_size_rewrite_and_later_append` covers it. The desktop session does not.

## Legacy

After replaying the world fixture, append the first three lines of `fixtures/legacy.log` to the same log. Select **Talents → Legacy**. Check Spirit at rank 2 of 3, the next rank, and the combat notice. Press Escape and check that **Legacy** has focus in Talents.

Return home, open the pause wheel and move one page left. Select **Legacy**. Append line 4 to see **Challenges** with Across Duskwood at 3 of 4. Append line 5 to see **Rewards** with Trailkeeper earned and Pathfinder locked. Return to the same wheel page and append line 6. The Legacy slice should dim and show the level requirement. Standalone mode can inspect the data. The game supplies each section and confirms changes in a launcher session.

## Collections

Replay the world fixture, then append line 1 of `fixtures/collections.log`. Move one page left on the pause wheel and open **Collections**. Check that Chestnut Mare is active. Select Swift Gryphon and check that the detail explains why it cannot fly.

Open **Pets** and search for `Dragon`. Pippin should match by species. Clear the search, select **Favorites only**, and try the on-screen keyboard. Escape closes the keyboard. Page Down steps through **Toys**, **Heirlooms**, and **Appearances**. Check the toy tooltip, the heirloom filter notice, and the worn look.

Append line 2 to enter combat. Return to **Pets** with only favorites showing, then append line 3. The list should be empty and Pippin's details should disappear. Escape returns to Home. Append line 4 to log out. The standalone companion can browse the lists. The transport tests cover controller capture, the game window, and the cells used for picks and actions.

## Professions and LevelSmith

Replay the world fixture and wait for **Deliver the Letter**. Append the first four profession records with a current timestamp. The first overview has the profession closed. The next one opens it. The companion follows this change only on fresh reports.

```bash
prof=.agents/skills/verify-armada/fixtures/professions.log
head -n 4 "$prof" | sed "s#^#$(date '+%-m/%-d %H:%M:%S.%3N  ')#" >> "$log"
```

1. Check **Leatherworking** at **231 (+5) / 300**, with **Hill Belt** selected. Check that **Favorites** contains the belt. Choose **Track recipe** and return Home. The belt replaces the quest.
2. Select the Home card and open **Guide**. Track **Cured Hide** and return Home. Check for four crafts to skill 235 and two of four Heavy Hide.
3. Append line 5 with `sed -n '5p' "$prof" >> "$log"`. The card should advance to **Trail Vest** without a tap. Open the card, untrack the guide, and return Home. Check that the quest is back. The belt should still appear in **Quests**.
4. Open the belt. Append line 6 to show **Make Space** with the cursor on Thick Leather and Disenchant available for inspection. Append line 7 to return to the recipe.

Standalone mode cannot send game actions. The simulated transport tests cover the recipe selection, craft, Make Space, Disenchant return and Skills reset cells. A return checks for room once. Creating the item requires a new press.

## Social

Replay the world fixture and append the first seven lines of `fixtures/social.log`. Open **Social** from the bottom strip.

1. Check the two online and two offline friends. Select **Ash** and check the fishing note. Select **Sort** to put Ash first, then **All** to hide the offline group.
2. Open **Requests (2)**. Press Down twice and Enter. The second request shows **Today** and the Deadmines note. Append line 8. Both the selection and the requests should disappear.
3. Open **Recent Allies** and select Scout-Field. Check the pin, activity and last meeting. Append lines 9 and 10 separately to see **Loading** and **No recent allies**.
4. Escape returns to Friends. Page Down opens **Guild**. Cycle **Sort** to **Rank** and check that the officer comes first. Page Down opens **Party / Raid**.
5. Return to Friends, select Ash and choose **Whisper**. Chat should show the draft hint for Ash. No message is sent.

Standalone sessions can inspect rows. The simulated transport tests cover the pick window, acknowledgements and action cells.

## Buffs and debuffs

Replay the world fixture, then append `fixtures/auras.log` to the same log. The record continues at sequence 7. Open the pause wheel with F6 or **Home**, press PageUp (or the ‹ control) to move one page left, and select **View Buffs**. The heading is **Buffs and debuffs**. The grid groups **Magic**, **Poison**, **Yours**, **From others**, **Weapon enchants**, **Food & flasks**, and **Other buffs**. The open detail shows **Frost Nova**, **Frozen in place.**, and **Inspect only. Start WoW with Armada to remove your buffs.** The poison cell is Crippling Poison and the from-others cell is Power Word: Fortitude; their full names appear when that cell is selected. Standalone mode can inspect the lists. Removing an aura needs the live game.

## Building interiors

After the release build, run the synthetic interior walk. It needs ImageMagick (`magick` or `convert`) and `import`. The script sets `ICED_BACKEND=tiny-skia` and checks home and map colors as the fixture moves inside and outside.

```bash
.agents/skills/verify-armada/scripts/interiors
```

The script proves the Rust interior meshes on both companion maps. Art from a real client still needs Thor.

## Navigation art

After the release build, run the navigation-art script. It defaults to `armada/target/release/ds-forever-armada`. Set `ARMADA_BINARY` to check another executable. It needs ImageMagick and `import`.

```bash
.agents/skills/verify-armada/scripts/navigation-art
```

The three cases are a pack already in the art cache, a pack that arrives after the dashboard is up, and an override directory. Each case uses a fresh XDG home. A player's cache that survives from one Linux launch to the next is the same directory layout, kept under their real cache home rather than this disposable one.
