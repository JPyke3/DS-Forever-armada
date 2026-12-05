# DS Forever Armada

DS Forever Armada is a launcher and second-screen companion for World of Warcraft: Forever on AArch64 Armada Linux. It uses Armada’s installed ARM64 Proton. The AppImage does not contain Proton or any Blizzard files. The preview covers installation and launch. It is not a replacement for the full Android UI yet.

## Play on an AYN Thor

1. In Steam, install **Proton Experimental (ARM64)** and **Steam Linux Runtime 4 (ARM64)** if Armada has not already set them up.
2. Switch to Desktop Mode. Download the AArch64 AppImage from [Releases](https://github.com/JPyke3/DS-Forever-armada/releases).
3. Make the AppImage executable in your file manager or run `chmod +x DS-Forever-Armada-*.AppImage`. Open it.
4. Select your region and choose **Install directly**, or choose the folder containing `.build.info`, `Data/`, and `_forever_/Wow-arm64.exe`. The launcher does not use the Windows x86-64 executable.
5. Sign in with your own entitled Battle.net account. Use WoW’s sign-in screen, or choose **Configure Login** and **Use once** before starting the game. DS Forever does not save your password. The temporary login expires, so use WoW’s sign-in screen if a first boot takes too long.

The launcher installs the bundled add-ons, enables their game log, and starts WoW. During initial setup the upper display shows startup checks and the lower display shows the active prompt. The companion uses the lower display while WoW runs. The current source build extracts supported fonts and textures from your own game files. A streamed install may not have the art yet. Run with `--choose` to pick another folder or configure sign-in before starting.

If FUSE cannot mount the AppImage, run `APPIMAGE_EXTRACT_AND_RUN=1 ./DS-Forever-Armada-aarch64.AppImage`. The default download and Wine prefix are under `~/.local/share/ds-forever-armada/`. Proton output goes to `~/.local/state/ds-forever-armada/session.log`. Run with `DSF_PROTON=/path/to/arm64-proton` to choose another installed tool directory containing `proton`.

The earlier `v0.1.0-preview.1` release uses the original validation dashboard, not the current source UI. Neither is a stable release. The [UI parity gate](docs/ui-parity.md) covers the remaining live checks and features. This Linux fork does not build Android or Windows apps. To update it, replace the AppImage. Game data and `WTF/` settings stay outside it.

## Build the AppImage

Build on AArch64 Linux with Bash, curl, Python 3, a C++ compiler, zlib headers, GNU coreutils, and squashfs-tools 4.6 or later. The target needs Armada with Python 3, GTK 4, PyGObject, Cairo, Pillow, and ARM64 Proton.

```sh
python3 -m unittest discover -s armada/tests -v
armada/build-casc.sh dist/dsf-casc-read
APPIMAGE_CASC_HELPER=dist/dsf-casc-read armada/build.sh dist/DS-Forever-Armada-aarch64.AppImage
```

`armada/build.sh` fetches the pinned AppImage runtime and checks its digest before packaging. Run `armada/build-appimage.sh --help` for the offline inputs.

## Licenses

DS Forever Armada is a fork of [DS Forever](https://github.com/Jreese702/DS-Forever). See [LICENSE](LICENSE) and [THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES). This is an unofficial community project. Blizzard does not endorse it.
