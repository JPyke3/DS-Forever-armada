# DS Forever Armada

DS Forever Armada is a launcher and second-screen companion for World of Warcraft: Forever on AArch64 Armada Linux. It uses an external ARM64 Proton runtime. The AppImage contains neither Proton nor Blizzard files. `v0.1.0-preview.2` is a development checkpoint. Sign-in was reached on a Thor with the [tested compatibility stack](docs/ui-parity.md#current-thor-checkpoint). In-world parity is not verified.

## Play on an AYN Thor

1. Install **Steam Linux Runtime 4 (ARM64)**. Follow the [tested compatibility setup](docs/ui-parity.md#current-thor-checkpoint) if stock Proton stalls before sign-in.
2. Switch to Desktop Mode. Download the AArch64 AppImage from [Releases](https://github.com/JPyke3/DS-Forever-armada/releases).
3. Make the AppImage executable in your file manager or run `chmod +x DS-Forever-Armada-*.AppImage`. Open it.
4. Watch the startup checks on the upper display and follow the prompt on the lower display. Select your region and choose **Install directly**, or choose the folder containing `.build.info`, `Data/`, and `_forever_/Wow-arm64.exe`.
5. Sign in with your own entitled Battle.net account. Prefer WoW’s sign-in screen. **Configure Login** and **Use once** write credentials to a temporary `login.txt` beside the selected client. Use this option only with a client you trust. The file expires. This preview does not reuse saved credentials.

Select **Play** when the checks finish. The launcher installs the bundled add-ons, enables their game log, and starts WoW. The companion takes over the lower display. The shared startup animation reveals art from your game files as it becomes available. Open **Menu** to change folders, configure sign-in, or update an installation created by DS Forever. The launcher downloads QuestieDB from its publisher. Polestar is optional.

If FUSE cannot mount the AppImage, run `APPIMAGE_EXTRACT_AND_RUN=1 ./DS-Forever-Armada-aarch64.AppImage`. The default download and Wine prefix are under `~/.local/share/ds-forever-armada/`. Proton output goes to `~/.local/state/ds-forever-armada/session.log`. Run with `DSF_PROTON=/path/to/arm64-proton` to choose another installed tool directory containing `proton`.

The [preview checkpoint](docs/preview-2.md) records what changed and where to resume. The [UI parity gate](docs/ui-parity.md) records the verification required for a stable release. This Linux fork does not build Android or Windows apps. To update it, replace the AppImage. Game data and `WTF/` settings stay outside it.

To add in-game graphics tuning, open **Menu** and select **Install Forever Smart Graphics**. Open `/fsg` in WoW to choose a target FPS and enable Smart mode. The launcher keeps any existing copy of the add-on. The [fork catalogue](docs/forever-forks.md) and [optimization review](docs/fork-optimizations.md) record the upstream performance work.

## Play from Steam Gaming Mode

1. In Desktop Mode on Armada, move the executable AppImage to a permanent folder such as `~/Applications`. Open it once to choose or install WoW.
2. In Steam, choose **Games → Add a Non-Steam Game to My Library → Browse** and select the AppImage. Name the shortcut **DS Forever Armada**. Under **Compatibility**, leave **Force the use of a specific Steam Play compatibility tool** unchecked. The AppImage starts ARM64 Proton for WoW.
3. Switch to Gaming Mode and launch **DS Forever Armada** from your library. Under the shortcut’s **Controller** settings, enable Steam Input and start with the **Gamepad** layout. Add a **Show Virtual Keyboard** binding to type through the Steam overlay. [Steam Input bindings](https://partner.steamgames.com/doc/features/steam_controller/legacy_mode)

On the Thor, Gamescope runs WoW on the top panel and the companion uses Armada’s bottom display. The bottom screen shell returns when the companion exits. On a single-display Steam session, the shortcut opens WoW on its own.

Use Steam’s **Performance Overlay Level** to show MangoHud. For Armada’s per-game tweaks, including Auto HDR, set the shortcut’s **Launch Options** to `/usr/libexec/armada/armada-game-launch %command%` and choose the HDR mode in Armada Control.

When you update the AppImage, replace it at the same path to keep using the same Steam shortcut and controller layout. You can use the project icon as the shortcut icon. [DS Forever Armada icon](armada/io.github.JPyke3.DSForeverArmada.png)

If Steam can’t mount the AppImage, use this setting for the shortcut’s **Launch Options**.

```sh
APPIMAGE_EXTRACT_AND_RUN=1 %command%
```

To reopen setup from Steam, use `%command% --choose`. Put any ARM64 Proton or graphics environment variables before `%command%`. This AppImage requires AArch64 Armada Linux. [Tested compatibility stack](docs/ui-parity.md#current-thor-checkpoint)

## Build the AppImage

Build on AArch64 Linux with Bash, curl, Python 3, a C++ compiler, zlib headers, LLVM’s `clang`, `llvm-dlltool`, and `lld-link`, GNU coreutils, and squashfs-tools 4.6 or later. Building GTK4 Layer Shell also requires Meson, GLib and GTK 4 development files, Wayland development files and protocols, and GObject Introspection. The target needs Armada with Python 3, GTK 4.14 or later, PyGObject, Cairo, Pillow, and ARM64 Proton.

```sh
python3 -m unittest discover -s armada/tests -v
armada/build-casc.sh dist/dsf-casc-read
bash armada/touch/build-post.sh "$PWD/dist/post.exe"
bash armada/build-layer-shell.sh dist/layer-shell
APPIMAGE_CASC_HELPER=dist/dsf-casc-read APPIMAGE_TOUCH_HELPER=dist/post.exe \
    APPIMAGE_LAYER_SHELL=dist/layer-shell \
    armada/build.sh dist/DS-Forever-Armada-aarch64.AppImage
```

`armada/build.sh` fetches the pinned AppImage runtime and checks its digest before packaging. Run `armada/build-appimage.sh --help` for the offline inputs.

## Build the Rust preview

The Rust preview runs the launcher, installer, and companion in one native executable. Iced draws the interface with the tiny-skia software renderer. The AppImage uses the existing game folder, XDG profile, and Proton prefix. It needs Wayland or X11, GLib, GdkPixbuf, and curl at runtime.

On launch, select **Local** under **How do you want to play?** to continue to the game setup or start your configured Steam game. **Remote** is disabled.

On Wayland desktop, the compositor chooses the companion's fullscreen output. In Gaming Mode on Thor, the play-mode chooser and the companion use the dedicated Gamescope bottom-screen socket.

Install Rust 1.89 or later and the GLib, GdkPixbuf, fontconfig, and xkbcommon development files. Build the CASC and touch helpers above before packaging the preview.

```sh
cargo test --locked --manifest-path armada/Cargo.toml
cargo build --locked --release --manifest-path armada/Cargo.toml
APPIMAGE_CASC_HELPER=dist/dsf-casc-read APPIMAGE_TOUCH_HELPER=dist/post.exe \
    APPIMAGE_RUST_BINARY=armada/target/release/ds-forever-armada \
    armada/build.sh dist/DS-Forever-Armada-rust-preview-aarch64.AppImage
```

Open the Rust preview AppImage with the same arguments as the current release. CI builds both artifacts. Use a disposable profile for fixture verification. The physical Thor release checks are in the [UI parity gate](docs/ui-parity.md).

## Licenses

DS Forever Armada is a fork of [DS Forever](https://github.com/Jreese702/DS-Forever). See [LICENSE](LICENSE) and [THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES). This is an unofficial community project. Blizzard does not endorse it.
