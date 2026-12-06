# DS Forever Armada

DS Forever Armada is a launcher and second-screen companion for World of Warcraft: Forever on AArch64 Armada Linux. It uses an external ARM64 Proton runtime. The AppImage contains neither Proton nor Blizzard files. `v0.1.0-preview.2` is a development checkpoint. Sign-in was reached on a Thor with the [tested compatibility stack](docs/ui-parity.md#current-thor-checkpoint). In-world parity is not verified.

## Play on an AYN Thor

1. Install **Steam Linux Runtime 4 (ARM64)**. Follow the [tested compatibility setup](docs/ui-parity.md#current-thor-checkpoint) if stock Proton stalls before sign-in.
2. Switch to Desktop Mode. Download the AArch64 AppImage from [Releases](https://github.com/JPyke3/DS-Forever-armada/releases).
3. Make the AppImage executable in your file manager or run `chmod +x DS-Forever-Armada-*.AppImage`. Open it.
4. On first launch, select your region. Choose **Install directly**, or choose the folder containing `.build.info`, `Data/`, and `_forever_/Wow-arm64.exe`.
5. When the checks finish, select **Play** and sign in in WoW. To sign in through Armada, select **Battle.net login**, enter your email and password, and choose **Save login** or **Use once**. Unlock the system wallet if prompted. Armada reuses a saved login for the same client.

The launcher installs the bundled add-ons, enables their game log, and starts WoW. A saved or one-use login uses a private, temporary `login.txt` beside the selected client. Save credentials only for a client you trust. The companion takes over the lower display. The startup animation reveals art from your game files as it becomes available. Open **Menu** to change folders, replace or forget your login, or update an installation created by DS Forever. The launcher downloads QuestieDB from its publisher. Polestar is optional.

If FUSE cannot mount the AppImage, run `APPIMAGE_EXTRACT_AND_RUN=1 ./DS-Forever-Armada-aarch64.AppImage`. The default download and Wine prefix are under `~/.local/share/ds-forever-armada/`. Proton output goes to `~/.local/state/ds-forever-armada/session.log`. Run with `DSF_PROTON=/path/to/arm64-proton` to choose another installed tool directory containing `proton`.

The [preview checkpoint](docs/preview-2.md) records what changed and where to resume. The [UI parity gate](docs/ui-parity.md) records the verification required for a stable release. This Linux fork does not build Android or Windows apps. To update it, replace the AppImage. Game data and `WTF/` settings stay outside it.

To add in-game graphics tuning, open **Menu** and select **Install Forever Smart Graphics**. Open `/fsg` in WoW to choose a target FPS and enable Smart mode. The launcher keeps any existing copy of the add-on. While Smart mode is on, the launcher’s frame limit steps aside for the next start and the saved choice stays. It applies again when Smart mode is off. Low-memory graphics still apply. The [fork catalogue](docs/forever-forks.md) and [optimization review](docs/fork-optimizations.md) record the upstream performance work.

## Play from Steam Gaming Mode

1. In Desktop Mode on Armada, move the executable AppImage to a permanent folder such as `~/Applications`. You can choose or install WoW on your first Gaming Mode launch.
2. In Steam, choose **Games → Add a Non-Steam Game to My Library → Browse** and select the AppImage. Name the shortcut **DS Forever Armada**. Under **Compatibility**, leave **Force the use of a specific Steam Play compatibility tool** unchecked. The AppImage starts ARM64 Proton for WoW.
3. Switch to Gaming Mode and launch **DS Forever Armada** from your library. Under the shortcut’s **Controller** settings, enable Steam Input and start with the **Gamepad** layout. Add a **Show Virtual Keyboard** binding to type through the Steam overlay. [Steam Input bindings](https://partner.steamgames.com/doc/features/steam_controller/legacy_mode)

In Thor Gaming Mode, the upper display shows setup, Battle.net entry, and the launcher controls. The lower display shows the checks and offers touch shortcuts, including **Play** and **Battle.net login** when the game is ready. The Steam overlay and virtual keyboard stay on the upper display. After you select **Play**, Gamescope runs WoW on the upper display and the companion on the lower display. The lower-screen shell returns when the launcher session ends. With one display, the launcher shows setup and checks together.

In Desktop Mode or Gaming Mode, press **Start** while WoW has focus and you're out of combat to open the companion's pause wheel. Use the D-pad to move the selection, the bumpers to change wheel pages, and **A** to open the selected room. The D-pad and **A** also navigate room controls. Press **B** or **Start** to give the controller back to WoW. Entering combat returns it automatically.

Use Steam’s **Performance Overlay Level** to show MangoHud. For Armada’s per-game tweaks, including Auto HDR, set the shortcut’s **Launch Options** to `/usr/libexec/armada/armada-game-launch %command%` and choose the HDR mode in Armada Control.

When you update the AppImage, replace it at the same path to keep using the same Steam shortcut and controller layout. You can use the project icon as the shortcut icon. [DS Forever Armada icon](armada/io.github.JPyke3.DSForeverArmada.png)

If Steam can’t mount the AppImage, use this setting for the shortcut’s **Launch Options**.

```sh
APPIMAGE_EXTRACT_AND_RUN=1 %command%
```

To open setup directly from Steam, use `%command% --choose`. Put any ARM64 Proton or graphics environment variables before `%command%`. This AppImage requires AArch64 Armada Linux. [Tested compatibility stack](docs/ui-parity.md#current-thor-checkpoint)

## Build the AppImage

Iced uses wgpu for the launcher and companion, preferring a hardware Vulkan adapter on Thor. If wgpu cannot initialize, Iced falls back to tiny-skia. On a Wayland desktop, the compositor chooses the companion's fullscreen output. In Gaming Mode on Thor, the companion uses the dedicated Gamescope bottom-screen socket.

To see which GPU and backend Iced selects, launch with `RUST_LOG=iced_wgpu::window::compositor=info`. Use `ICED_BACKEND=tiny-skia` to run the UI with software rendering.

Build on AArch64 Linux with Rust 1.89 or later, Bash, curl, Git, Python 3, a C++ compiler, GNU coreutils, and squashfs-tools 4.6 or later. Install the GLib, GdkPixbuf, fontconfig, xkbcommon, and zlib development files, plus LLVM's `clang`, `llvm-dlltool`, and `lld-link`.

```sh
cargo test --locked --manifest-path armada/Cargo.toml
cargo build --locked --release --manifest-path armada/Cargo.toml
armada/build-casc.sh dist/dsf-casc-read
bash armada/touch/build-post.sh "$PWD/dist/post.exe"
APPIMAGE_CASC_HELPER=dist/dsf-casc-read APPIMAGE_TOUCH_HELPER=dist/post.exe \
    armada/build.sh dist/DS-Forever-Armada-aarch64.AppImage
```

`armada/build.sh` packages the release binary from `armada/target/release/`. Set `APPIMAGE_RUST_BINARY` if you built it elsewhere. The script fetches the pinned AppImage runtime and checks its digest. Run `armada/build-appimage.sh --help` for offline inputs.

The AppImage needs Wayland or X11, GLib, GdkPixbuf, and curl at runtime. For game launch it also needs ARM64 Proton. Saving a login requires libsecret and a Secret Service wallet such as KDE Wallet. Use a disposable profile for [fixture verification](.agents/skills/verify-armada/SKILL.md).

## Licenses

DS Forever Armada is a fork of [DS Forever](https://github.com/Jreese702/DS-Forever). See [LICENSE](LICENSE) and [THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES). This is an unofficial community project. Blizzard does not endorse it.
