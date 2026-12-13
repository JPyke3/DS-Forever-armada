# Playing and building Respec: Forever

## Play on an AYN Odin or Thor

### Install the WoW compatibility runtime

Install Proton from the Armada Store to use the default build.

To use the patched WoW compatibility build, switch to Desktop Mode and open Steam. In the Steam library, enable the **Tools** filter. Install **Steam Linux Runtime 4 (ARM64)** and **Proton Experimental (ARM64)** in Steam's default library.

Download and read the installer in a terminal.

```sh
curl -fL --proto '=https' -o install-wow-proton.sh \
    https://raw.githubusercontent.com/JPyke3/DS-Forever-armada/main/armada/install-wow-proton.sh &&
    less install-wow-proton.sh
```

After reviewing the script, run it as your desktop user.

```sh
bash install-wow-proton.sh
```

The script verifies the pinned Proton archive and copies the ARM64 graphics DLLs from your Steam installation. This setup reached character creation on a single-screen Odin 3 Portal with its system Vulkan driver. [Proton compatibility build](https://github.com/aanze/wow-arm64-armada/releases/tag/proton-11.0-2e-arm64-fix-1)

Select **proton-11.0-2e-arm64-fix** in **Proton version** to use this build. If the script reports an incompatible existing tool, move the directory it prints out of Steam’s `compatibilitytools.d` and run the script again. The Thor sign-in test also used a separate Vulkan driver. [Thor Turnip setup](ui-parity.md#current-thor-checkpoint)

### Open the AppImage

If you already use DS Forever Armada, keep the AppImage at the same path so your Steam shortcut still works. Respec reuses the game folder, Proton prefix, settings, and saved login. There is no need to move your files.

1. Download `Respec-Forever-aarch64.AppImage` from [Releases](https://github.com/JPyke3/DS-Forever-armada/releases).
2. Make the AppImage executable in your file manager or run `chmod +x Respec-Forever-*.AppImage`. Open it.
3. On first launch, open **Game → Game region** and select **US**, **EU**, **Korea**, or **Taiwan**. Confirm **Install directly** to download the game, or select **Choose folder** and point it to the folder containing `.build.info`, `Data/`, and `_forever_/Wow-arm64.exe`.
4. When the checks finish, select **Play WoW Forever** and sign in in WoW. To sign in through Respec, select **Battle.net login**, enter your email and password, and choose **Save login** or **Use once**. Unlock the system wallet if prompted. Respec reuses a saved login for the same client.

Use left and right on the D-pad or left stick to switch between **Game**, **Graphics**, **Add-ons**, and **System**. The bumpers also switch sections. Move up or down to choose a row. Press **A** to select it. Press **B** to cancel a dialog or return to the first row of **Game**. Press **B** there to open the quit prompt.

Press **Start** for the quick ring. Aim the left stick and release it, or choose a direction on the D-pad and press **A**. You can also tap sections, rows, and prompts. On a keyboard, use the arrow keys, **Q** and **E** for the bumpers, **Enter** to select, **Escape** to go back, and **Space** for the ring.

The launcher shows the animated fairy throughout setup. Its sparks move across a black background while game art is unavailable. Once Respec has cached paintings from your game files, the fairy reveals them.

Open **Game → Launch checks** to review the client and runtime. Use **Graphics** to change Vela, 3D render scale, frame limit, and memory settings after setup.

On a normal launch, tagged AppImages check GitHub Releases for a newer Respec version, including previews. Respec compares SemVer precedence, so `preview.10` follows `preview.9`. Older releases and changes to build metadata alone never prompt an update.

Choose **Update and restart** to verify the download against GitHub’s SHA-256 digest and replace the AppImage at the same path. If the new launcher fails to display its window and confirm the expected version within 45 seconds, Respec restores the previous AppImage. Choose **Skip for this launch** to continue to the WoW checks. Those checks also continue when GitHub is unavailable.

If you use DS Forever Armada Preview 5 or earlier, install a release that includes the updater manually once. Source builds, untagged AppImages, and explicit launcher options such as `--choose` or `--update` proceed directly to their usual action.

**Mainland China (CN)** requires [NetEase sign-in in a browser](https://github.com/Jreese702/DS-Forever/blob/6439cef143ae0cc16a878c770fd930689c998a46/companion/app/src/main/java/com/jrees/wowcompanion/GameRegion.kt#L94-L99). WoW’s in-game password screen cannot complete that step. Respec can read CN patch tables, but it cannot launch a mainland China session. A saved CN region, a CN build, or an inherited CN portal stops setup. If you also play in a supported region, select it and confirm its game folder.

The launcher installs the bundled add-ons, enables their game log, and starts WoW. A saved or one-use login uses a private, temporary `login.txt` beside the selected client. Save credentials only for a client you trust. On Thor, the companion takes over the lower display. Open **Game → Battle.net login** to replace or forget your login. Open **System** to change folders or **Check for updates** on an installation created by Respec. The launcher downloads QuestieDB from its publisher. Polestar is optional.

For a game-only session, open **Add-ons** and turn off **Respec enhancements**. On the next launch, Respec moves its bundled add-ons and the packages it manages to `Interface/.dsf-disabled-addons` and leaves the lower display available. Your other add-ons, saved variables, and optional install choices stay in place. Turn enhancements back on to restore the moved add-ons before you play.

If FUSE cannot mount the AppImage, run `APPIMAGE_EXTRACT_AND_RUN=1 ./Respec-Forever-aarch64.AppImage`. The default download and Wine prefix are under `~/.local/share/ds-forever-armada/`. Proton output goes to `~/.local/state/ds-forever-armada/session.log`.

Set `DSF_RECLAIM_LOG_PADDING=1` when starting the launcher to free disk blocks used by consumed add-on padding in `Logs/General.log`. This opt-in applies to the companion started by the launcher for a Respec-managed WoW Forever installation. The log keeps its logical size and the latest 8 MiB. Reclaimed padding reads back as zero bytes. Keep the option off if you rotate or edit the log while playing. Linux cannot make the identity and content checks atomic with hole punching. Reclamation stops if the log changes identity or the filesystem refuses the operation.

Game data and `WTF/` settings stay outside the AppImage.

To add in-game graphics tuning, open **Add-ons → Smart Graphics** and select **On**. Open `/fsg` in WoW to choose a target FPS and enable Smart mode. The launcher keeps any existing copy of the add-on. While Smart mode is on, the launcher’s frame limit steps aside for the next start and the saved choice stays. It applies again when Smart mode is off. Low-memory graphics still apply. The [fork catalogue](forever-forks.md) and [optimization review](fork-optimizations.md) record the upstream performance work.

### Choose a Proton version

Open **System → Proton version**. **Automatic (Armada default)** first looks for an executable `compatibilitytools.d/armada-proton/proton` in your Steam directory. Armada Store Proton can run without **Steam Linux Runtime 4 (ARM64)**. If Armada Store Proton is unavailable, Automatic tries the system ARM64 Proton. With **Steam Linux Runtime 4 (ARM64)** installed, Automatic then tries other Steam ARM64 builds, starting with the patched compatibility build when available.

Select a build to save it for future launches. If the saved version becomes unavailable, select **Proton version** on the error screen to choose an installed build or return to **Automatic (Armada default)**. After saving the version, select **Try again**.

For a launch-specific override, set `DSF_PROTON=/path/to/arm64-proton` to a directory containing an executable `proton`. The override takes precedence over the saved choice.

## Play from Steam Gaming Mode

1. In Desktop Mode on Armada, move the executable AppImage to a permanent folder such as `~/Applications`. You can choose or install WoW on your first Gaming Mode launch.
2. In Steam, choose **Games → Add a Non-Steam Game to My Library → Browse** and select the AppImage. Name the shortcut **Respec: Forever**. Under **Compatibility**, leave **Force the use of a specific Steam Play compatibility tool** unchecked. The AppImage starts ARM64 Proton for WoW.
3. Switch to Gaming Mode and launch **Respec: Forever** from your library. Under the shortcut’s **Controller** settings, enable Steam Input and start with the **Gamepad** layout. Add a **Show Virtual Keyboard** binding to type through the Steam overlay. [Steam Input bindings](https://partner.steamgames.com/doc/features/steam_controller/legacy_mode)

In Thor Gaming Mode, the upper display shows setup, Battle.net entry, and the launcher controls. The lower display shows the checks and offers touch shortcuts, including **Play** and **Battle.net login** when the game is ready. The Steam overlay and virtual keyboard stay on the upper display. After you select **Play**, Gamescope runs WoW on the upper display and the companion on the lower display. The lower-screen shell returns when the launcher session ends. With one display, open **Game → Launch checks** after setup.

On a single Steam display with X11 or XWayland, the companion appears over the game when you enter the world. Tap **Chat**, **Quests**, the map or **Bags** to open a room. In Chat, **Type** opens the companion keyboard. On the map, **Y** switches between the compact view and the larger map with buffs, debuffs and mail. Press **B** to close a detail or return to the game. Hold a party row to set focus. Starting Respec outside Steam on one display keeps the companion windowed.

With standard controls in Desktop Mode or Gaming Mode, press **Start** while WoW has focus and you're out of combat to open the companion's ring. Aim at a room and let the stick return to center. Use the bumpers to change ring pages and the D-pad for the four shortcuts below the ring. To confirm with a button, choose the button under **Settings → Controller → Pause menu → Pick**.

With standard controls on two screens, tap **Browse** on Home or press **Select** to return to the last main room. The shortcut uses the default UI-focus key when it's available. Party mode and pending invitations keep priority. Tap the room title or press **Start** to reopen the ring. Combat returns the controller to WoW.

- **Bumpers** follow the room names in the header. In Polestar, the header also shows neighboring action groups.
- **Triggers** or a horizontal swipe turn pages in Bags, Spellbook and Friends. Use the D-pad within the grid. Press the filter button twice to switch between Overview and Details.
- **Settings → Bottom screen** controls idle wing layout, wing size and the Home target. **Settings → General → Motion** reduces room transitions.

The prompts between the spell wings follow the same physical button layout as the wings. With the standard Steam Input mapping, use these buttons.

| Action | Nintendo | Xbox |
| --- | --- | --- |
| Inspect or select | B | A |
| Back or Home | A | B |
| Item options, Bind, social actions or Polestar steps | Y | X |
| Filter or Polestar actions | X | Y |

Home shows player health and power above the map. A selected target appears on the right. A tilde (`~`) marks a player estimate. A striped bar with `?` means WoW has withheld the current value.

Open **Chat** or **Bags** from the Start ring. Home also offers a Chat shortcut when the target panel is empty. Drafts stay with their destinations. On **All**, use **Send to** to choose a destination. Check the recipient before pressing **Send**. Standalone mode offers **Copy draft**. Whispers opened from a player menu stay copy-only until you explicitly choose a destination.

When you press **Send**, the add-on writes the message text and destination to the local game log (`Logs/General.log`) so Respec can check them before delivery. The record can remain even if sending fails. Review the log before sharing it.

For optional offline dictation, install PipeWire’s `pw-record` and whisper.cpp’s `whisper-cli` on your path. Set `DSF_WHISPER_MODEL` to the absolute path of a local multilingual Whisper model. Hold **Hold to Talk** while speaking, then release it to transcribe. Review the draft before sending. Escape cancels recording. Respec removes the temporary audio and transcript when dictation finishes or you cancel.

Use Steam’s **Performance Overlay Level** to show MangoHud. For the operating system’s per-game tweaks, including Auto HDR, set the shortcut’s **Launch Options** to `/usr/libexec/armada/armada-game-launch %command%` and choose the HDR mode in Armada Control.

When you update the AppImage manually, replace it at the same path to keep your Steam shortcut and controller layout. You can use [Tide](../armada/io.github.JPyke3.Respec.png) as the shortcut icon.

If Steam can’t mount the AppImage, use this setting for the shortcut’s **Launch Options**.

```sh
APPIMAGE_EXTRACT_AND_RUN=1 %command%
```

To open setup directly from Steam, use `%command% --choose`. Put any ARM64 Proton or graphics environment variables before `%command%`. This AppImage requires AArch64 Armada Linux. [Tested compatibility stack](ui-parity.md#current-thor-checkpoint)

### Controller focus on Thor

Dual-screen Gaming Mode enables experimental controller focus when you use the companion. Use one Steam Input gamepad with the **Gamepad** layout. Respec reserves **Start** and **Select** for the whole session.

Once you enter the world, press **Start** for the ring or **Select** for the last room, even in combat. A blue halo surrounds the lower screen and an arrow points down from the darkened edge of the upper screen. Click the left stick on the ring for power options.

Press **Select** again to return control to WoW. Opening live bag actions also returns control to WoW. Release held buttons and center the sticks before using them again.

Rumble is unavailable in this mode. If Steam disconnects the virtual pad, relaunch the game to reconnect it. To restore standard controls, set the shortcut’s **Launch Options** to `DSF_CONTROLLER_FOCUS=0 %command%`. If you already have launch options, prefix them with `DSF_CONTROLLER_FOCUS=0`.

## Build the AppImage

Run the build commands from the repository root.

Iced uses wgpu for the launcher and companion, preferring a hardware Vulkan adapter on Thor. If wgpu cannot initialize, Iced falls back to tiny-skia. On a Wayland desktop, the compositor chooses the companion's fullscreen output. In Gaming Mode on Thor, the companion uses the dedicated Gamescope bottom-screen socket.

To see which GPU and backend Iced selects, launch with `RUST_LOG=iced_wgpu::window::compositor=info`. Use `ICED_BACKEND=tiny-skia` to run the UI with software rendering.

Build on AArch64 Linux with Rust 1.95 or later, Bash, curl, Git, Python 3, a C++ compiler, GNU coreutils, and squashfs-tools 4.6 or later. The launcher uses `if let` guards, which Rust stabilized in 1.95. Install the GLib, GdkPixbuf, fontconfig, xkbcommon, and zlib development files, plus LLVM's `clang`, `llvm-dlltool`, and `lld-link`.

```sh
cargo test --locked --manifest-path armada/Cargo.toml
cargo build --locked --release --manifest-path armada/Cargo.toml
armada/build-casc.sh dist/respec-casc-read
bash armada/touch/build-post.sh "$PWD/dist/post.exe"
APPIMAGE_CASC_HELPER=dist/respec-casc-read APPIMAGE_TOUCH_HELPER=dist/post.exe \
    armada/build.sh dist/Respec-Forever-aarch64.AppImage
```

`armada/build.sh` packages the release binary from `armada/target/release/`. Set `APPIMAGE_RUST_BINARY` if you built it elsewhere. The script fetches the pinned AppImage runtime and checks its digest. Run `armada/build-appimage.sh --help` for offline inputs.

Set `APPIMAGE_RELEASE_TAG` to the GitHub release tag when building a release locally. The AppImage workflow sets this from the Git tag. The packaged launcher reports that version with `--version` and uses it to compare releases.

The AppImage needs Wayland or X11, GLib, GdkPixbuf, and curl at runtime. For game launch it also needs ARM64 Proton. Saving a login requires libsecret and a Secret Service wallet such as KDE Wallet. Use a disposable profile for [fixture verification](../.agents/skills/verify-armada/SKILL.md).

### Release compatibility

Publish both AppImages from the tagged workflow artifact. The one named `DS-Forever-Armada-aarch64.AppImage` is an identical copy for older updaters. Respec looks for `Respec-Forever-aarch64.AppImage`. Keep the existing repository URL in the updater while it hosts releases.

The `ds-forever-armada` directories, `DSF_*` launch options, and wallet schema still identify existing installations. The bundled add-ons retain the original author and saved variable names.

### Updating the icon

Edit [Tide](../armada/art/respec.svg), then export the desktop and add-on icons from the repository root with ImageMagick and librsvg.

```sh
magick -background none -density 384 RSVG:armada/art/respec.svg -resize 512x512 -strip PNG32:armada/io.github.JPyke3.Respec.png
magick armada/io.github.JPyke3.Respec.png -resize 64x64 -depth 8 -type TrueColorAlpha -strip -compress none armada/assets/addons/WowCompanion/Media/respec.tga
(cd armada/assets/addons && md5sum WowCompanion/Media/respec.tga)
```

Replace the matching line in [the add-on manifest](../armada/assets/manifest.txt) with the checksum output.
