# Build and test on the AYN Thor

Use rootless Podman on AArch64 Linux from the repository root. The first run needs network access for Debian packages, Rust, Cargo crates, CascLib, LLVM-MinGW and the AppImage runtime. The build runs inside the container. The resulting AppImage runs on the Thor.

## Reuse the build environment

Run these commands on a fresh checkout or return to the same checkout after a reboot.

```sh
armada/tools/container setup
armada/tools/container test
armada/tools/container package
armada/tools/container verify-package
```

The wrapper creates or starts **respec-pregame**. It mounts this checkout read-write at `/src`. The compiler, Cargo registry, build output under `/build`, and downloaded tools stay in the container. Your Steam library, display, wallet and controller devices are outside the mount. The wrapper disables SELinux label separation for this container to avoid relabeling the checkout. Use it with a trusted checkout.

The [setup script](../armada/tools/container-setup) installs the dependencies on Debian Bookworm and selects Rust 1.100.1. Changes to that script trigger setup on the next invocation. Cargo uses the checked-in lockfile. The [packaging script](../armada/tools/container-package) builds the game data reader, touch helper and Wine sign-in helper, packages them with the browser host, runs `--version`, and writes these files into your checkout.

- `dist/Respec-Forever-pregame-release-aarch64.AppImage`
- `dist/Respec-Forever-pregame-release-aarch64.AppImage.sha256`

Run `sha256sum -c dist/Respec-Forever-pregame-release-aarch64.AppImage.sha256` from the repository root to check the file. Keep the preview separate from your installed AppImage. It has no release tag and skips launcher self-updates. **Opening it normally uses your existing Respec settings, game and Proton prefix.** Use the verification command for a disposable profile.

## Iterate and verify

```sh
# Compile a development binary and run the launcher in a private X display.
armada/tools/container build
armada/tools/container verify launcher-forever bash -ec 'armada-ui doctor; sleep 5; armada-ui snapshot ready'

# Run a focused Rust test or an arbitrary command in the same environment.
armada/tools/container test launcher::addons
armada/tools/container rustfmt --edition 2024 --check armada/src/launch/browser.rs
armada/tools/container bash
```

Use `CARGO_BUILD_JOBS=2 armada/tools/container package` to reduce parallel compilation. The default is five build jobs. The wrapper runs Rust tests one at a time. On the Thor, a parallel run stalled in companion navigation and failed an installer test. Both passed in sequence. To exercise parallel execution, use `armada/tools/container test -- --test-threads=4`. `armada/tools/container package debug` produces a separate debug image. The release build is better for testing navigation with software rendering.

`verify-package` checks the release digest, extracts the AppImage in a scratch directory and drives the packaged launcher with a fake WoW client and stub Proton. It sends keyboard equivalents of D-pad, Select and Back. Use the button prompts shown by the launcher when testing on a controller. Check the snapshots and action logs in the three newest `dist/verification/verify-armada/run.*` folders. Check that Right opens Add-ons, Back restores the previous selection, and Left from Game opens Settings. The script compares the shape and position of the gold pointer in Game, Add-ons and Battle.net against Settings at 960×720 and 640×415. It compares add-on options with Settings pickers, checks the value column after scrolling and confirms that the saved region still says **Current** after moving down to EU. Review the full-screen and compact captures. All four category labels should fit. Pressing Up from the first add-on should highlight **Import ZIPs**. Back belongs in the footer. The last step selects **Exit launcher** and checks that the process stops without starting WoW. The script checks the Spoken preference and verifies that choosing a sign-in method did not start a game or write a password file. A missing build key in the fixture art log is expected. The [verification map](../.agents/skills/verify-armada/features/README.md) covers further journeys.

### Launcher artwork

The launcher downloads [Blizzard’s WoW Forever masthead](https://blz-contentstack-images.akamaized.net/v3/assets/blt9c12f249ac15c7ec/blt4d412035d16da095/6aa204fb2c0580bfcf273e54/masthead-art.jpg?format=jpg&width=1920), the WoW Forever and Battle.net marks from `forge.akamaized.net`, and the spellbook and engineering gear from `render.worldofwarcraft.com`. The [artwork loader](../armada/src/launcher/artwork.rs) lists the source files and SHA-256 digests. The launcher checks the bytes before display and stores verified files under `$XDG_CACHE_HOME/ds-forever-armada/launcher-v1/` or `~/.cache/ds-forever-armada/launcher-v1/`. Keep those images out of the repository and AppImage.

`verify-package` starts with an empty cache and a closed proxy. It simulates a Steam launch on one display and checks the selected icon on Game, Battle.net and the opening screen. At the Proton stub, it checks that Respec parked a companion add-on, kept Polestar active, restored a previously disabled Polestar module and left a manually installed add-on in place. A second session allows the three artwork hosts through the proxy. It turns on single-screen enhancements under **Settings → Experimental**, tests the menus and turns enhancements off again. A third session runs the windowed companion at 1240×1080. It checks that the dim logo ignores input, changes when a character enters the world and returns unchanged after logout. Each session writes its own evidence folder.

If artwork is missing, look for `Launcher artwork` in the session's `app.log`. The launcher retries transient download failures up to twice within a ten-second budget per file. If Blizzard changes an asset, check the replacement against its official source before changing its digest.

### Browser checks

The container skips the graphical WebKit test. Run it on a Linux host with Cage, D-Bus, Python 3, PyGObject, GTK 4 and WebKitGTK 6.0. It uses a private headless display and synthetic web pages.

```sh
/usr/bin/python3 -B -m unittest discover -s armada/battlenet/tests -v
```

The [Wine bridge checks](../armada/battlenet/bridge/README.md#build-and-checks) use a disposable Wine prefix and dummy child. Live Battle.net authentication, controller input on physical hardware, Steam overlay behavior, ZIP file picker focus and dual-screen placement require separate checks on the device. Keep account data and sign-in screenshots out of test evidence.

## Stop, recover or use another checkout

- Run `podman stop respec-pregame` after builds finish. The next wrapper command starts it again.
- If the wrapper reports a different checkout, run `export RESPEC_CONTAINER=respec-other` before the commands above. Each name owns a separate cache and checkout mount.
- If a download fails, rerun the command. To refresh a damaged runtime cache, run `armada/tools/container rm -f /build/runtime-aarch64 /build/runtime-aarch64.LICENSE` and package again.
- To deliberately discard the container and its caches, stop it and run `podman rm respec-pregame`. The checkout and `dist/` remain on the host.
