# DS Forever Armada

DS Forever Armada is a launcher and second-screen companion for World of Warcraft: Forever on AArch64 Armada Linux. It uses Armada’s installed ARM64 Proton. The AppImage does not contain Proton or any Blizzard files. The preview covers installation and launch. It is not a replacement for the full Android UI yet.

## Play on an AYN Thor

1. In Steam, install **Proton Experimental (ARM64)** and **Steam Linux Runtime 4 (ARM64)** if Armada has not already set them up.
2. Switch to Desktop Mode. Download the AArch64 AppImage from [Releases](https://github.com/JPyke3/DS-Forever-armada/releases).
3. Make the AppImage executable in your file manager or run `chmod +x DS-Forever-Armada-*.AppImage`. Open it.
4. Select your region and choose **Download game**, or use an existing Windows ARM64 WoW Forever installation. Select the folder containing `.build.info`, `Data/`, and `_forever_/Wow-arm64.exe`. The launcher does not use the Windows x86-64 executable.
5. Sign in with your own entitled Battle.net account in the game. DS Forever does not store your credentials.

The launcher installs the bundled DS Forever add-ons, enables their game log, and starts WoW. The companion reads that log for character, party, and quest information. On a dual-display desktop the companion opens on the lower display. The same AppImage opens the configured client next time. Run it with `--choose` to pick another folder.

If FUSE cannot mount the AppImage, run `APPIMAGE_EXTRACT_AND_RUN=1 ./DS-Forever-Armada-aarch64.AppImage`. The default download and Wine prefix are under `~/.local/share/ds-forever-armada/`. Proton output goes to `~/.local/state/ds-forever-armada/session.log`. Run with `DSF_PROTON=/path/to/arm64-proton` to choose another installed tool directory containing `proton`.

This Linux port does not yet include the Android companion’s touch controls, maps, art extraction, add-on marketplace, PC streaming, saved login, or app updater. It does not maintain Android or Windows builds. Update DS Forever by replacing the AppImage. Game data and `WTF/` settings stay outside it. This preview does not patch an existing game installation.

## Build the AppImage

Use Bash, curl, Python 3, GNU coreutils, and squashfs-tools 4.6 or later. You can build it on an x86-64 Linux host. The target needs AArch64 Armada with Python 3, GTK 4, PyGObject, and ARM64 Proton.

```sh
python3 -m unittest discover -s armada/tests -v
armada/build.sh dist/DS-Forever-Armada-aarch64.AppImage
```

`armada/build.sh` fetches the pinned AppImage runtime and checks its digest before packaging. Run `armada/build-appimage.sh --help` for the offline inputs.

## Licenses

DS Forever Armada is a fork of [DS Forever](https://github.com/Jreese702/DS-Forever). See [LICENSE](LICENSE) and [THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES). This is an unofficial community project. Blizzard does not endorse it.
