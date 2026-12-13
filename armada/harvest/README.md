# Harvest the local Respec UI kit

The harvester writes a private pack of the original WoW Forever fonts and UI textures. It reads your game files without downloading, repairing, or modifying them. Do not distribute the pack or its game-derived inputs.

## Build and run

Use Linux, Python 3.10 or newer, and Pillow. To use `--install`, also use a C and C++17 compiler, zlib development files, and a local CascLib Git checkout containing `38a34665624b8775bb875274b36191b21c38d97b`. The build script reads that object, patches a temporary copy, and prints the executable's SHA-256. It does not fetch source. Build on AArch64 for Armada, or set `CC` and `CXX` to cross-compilers with a matching zlib sysroot.

Run these commands from the Respec repository root. Use a new output directory outside all source trees.

```sh
cache=${XDG_CACHE_HOME:-$HOME/.cache}/ds-forever-armada
mkdir -p "$cache"
bash armada/harvest/build-native.sh /path/to/local/CascLib "$cache/respec-casc-read"
python3 armada/harvest/harvest.py --helper "$cache/respec-casc-read" \
    --install /path/to/WoW --out "$cache/kit-build-71309" --allow-missing
```

- Pass the directory that contains `.build.info` and `Data/`, not `_forever_/`. Close WoW before harvesting or read a snapshot of your game files.
- Pass `--cache /path/to/casc` to consult an existing loose cache. Its layout is `config/aa/bb/<key>`, `data/aa/bb/<key>`, or `patch/aa/bb/<key>` under the supplied root, matching the upstream Android `cacheDir/casc` layout. The input directory is read-only. Do not point this option at `Data/indices`.
- Set `--locale MASK` to a numeric CascLib locale mask if you need a locale other than `0x2` for enUS. Only one active `wowf` build row is supported.
- Use `--fonts-only` to skip the kit and its DB2 tables. Use `--decoded DIR` instead of `--install` to read already decoded objects named by decimal file data ID with no extension. Decoded input has no build ID or CASC integrity claim.
- The default is strict. `--allow-missing` permits omitted non-core files, listed in `manifest.json`. All three fonts and, in kit mode, all three `button_up` segments are required. The two UI atlas tables must parse in kit mode. Failed runs do not publish a pack. Use a fresh output path when retrying.

## What streamed storage contains

The Respec installer creates `.ds-streamed`, writes `.build.info` and `Data/config`, downloads the Windows client, and stores CDN indexes in `Data/indices`. Those `.index` files describe ranges in Blizzard CDN archives; they do not contain texture bytes. The game creates local `.idx` buckets and `data.NNN` segments as it streams. A local bucket maps the first nine bytes of an encoding key to a segment and offset. A partially resident BLTE may have valid metadata and only some of its frames.

The native reader delegates storage and ID lookup to CascLib. A read follows the root file data ID to a content key, then the encoding table to an encoded BLTE object. Some build paths need VFS root and child tables too. When a local object is absent, the patch looks for the exact encoded object in `--cache`. When a read of a local single-span asset fails, it can retry a loose cached copy. It does not reconstruct objects from CDN indexes, fetch missing tables or archive ranges, fix local indexes, or zero-fill encrypted assets. A bare streamed install is not a complete extraction source. Upstream's `GameFiles.kt` fetches missing tables and VFS parts into the separate cache over HTTPS. This port does not include that downloader.

## Output and consumers

| Path | Content |
| --- | --- |
| `fonts/morpheus.ttf` | Upstream title face, file data ID `615962` |
| `fonts/frizqt__.ttf` | Upstream body face, file data ID `615960` |
| `fonts/arialn.ttf` | Upstream number face, file data ID `615958` |
| `fonts.css` | Relative `@font-face` rules for web renderers. The aliases are `DSF Title`, `DSF Body`, and `DSF Numbers`. |
| `ui/kit/*.png` | Recipe names for textures, atlas cuts, loading scenes, minimap art, and aliases |
| `ui/*.png` | Bags and paper-doll art |
| `manifest.json` | Schema `1`. `source` identifies the input kind and, for CASC, the WoW build and CDN keys, `.build.info` SHA-256, and locale. `inputs` is keyed by decimal file data ID. `files` is keyed by relative output path. Both record byte size and SHA-256. CASC inputs also record the verified content key. `missing` maps absent outputs to errors. |

Use only paths recorded in `files`. For web CSS, load `fonts.css` and the fonts from the same pack. For native rendering, register the three files as app-local fonts, for example with Fontconfig's `FcConfigAppFontAddFile` before initializing Pango text. Read PNGs directly using the output path and optional `dimensions` field. Paths and image dimensions match the ported recipe operations, but byte-for-byte Android PNG equality and renderer parity have not been established.

This port covers the game-derived kit recipe, not the full Android art system. It supports fixed WDC5 atlas tables and top-mip BLP2 palette, DXT1/3/5, and BGRA textures. It skips encrypted DB2 sections when the DB2 blob is readable. It does not produce the separate cast kit, world maps, icon packs, or Android-generated `home_stone_*` composites. `ui/kit/home_stone_tile.png` and `ui/kit/home_stone_cracked.png` are the original game inputs for those composites. Upstream's `orig/` and `own/` Home art is copied next to this file (see below); `home.bin.gz` is not, because nothing reads it yet.

The native helper's input is one decimal file data ID per line. Invoke `respec-casc-read INSTALL LOCALE_MASK CACHE` with an empty final argument when no cache is available. The helper writes `ready` after opening the install. A successful request returns `ok SIZE CKEY\n` followed by exactly `SIZE` decoded bytes. A failed request returns `error MESSAGE\n` and no body. The Python CLI verifies the CKey before it uses the bytes.

## Copied upstream data

Upstream's data files are copied byte for byte from the same revision, at the paths upstream gives them, so a port of the room that reads one finds it where it expects it. Nothing changes them: they key by the game's ids and carry no game data.

| Path here | Upstream path (under `companion/app/src/main/assets/`) | Content |
| --- | --- | --- |
| `harvest/kit.json` | `assets/harvest/kit.json` | The recipe this tool and Respec's art loader run |
| `harvest/cast.json` | `assets/harvest/cast.json` | The cast bar's textures |
| `harvest/icons.json` | `assets/harvest/icons.json` | The icon pack's source textures |
| `harvest/npcicons.json` | `assets/harvest/npcicons.json` | The NPC icon strip's source textures |
| `harvest/poiicons.json` | `assets/harvest/poiicons.json` | The map's service-icon strip |
| `harvest/dungeonmap.json` | `assets/harvest/dungeonmap.json` | Each dungeon floor's map tiles |
| `harvest/orig/`, `harvest/own/` | `assets/harvest/orig/`, `own/` | The Home button's source and finished art |
| `../maps/worldmap.json` | `assets/harvest/worldmap.json` | Each world map's rectangle on the globe |
| `../ui/npc_kinds.json` | `assets/ui/npc_kinds.json` | Which pin an NPC wears |
| `../dungeons/dungeons.json` | `assets/dungeons/dungeons.json` | The dungeon atlas table |
| `../thirdparty/sreyes/` | `assets/thirdparty/sreyes/` | Four dungeon maps by Santiago Reyes |

Five of `own/`'s eight pictures and one of `orig/`'s are the same files as `../art/`, which stays the source of truth for the pack. `dungeons.json` is GPL-3 with the project and credits cMaNGOS (GPL-2) and QuestieDB (GPL-3); the Santiago Reyes maps are his, credited under the terms in `../../THIRD_PARTY_NOTICES`. The executable embeds the world map, dungeon atlas and dungeon floor recipes. The AppImage also includes the four original Reyes JPEGs and their notices.

## Local dungeon maps

The companion reads Map, AreaTable and WMOAreaTable through the local CASC helper. It joins Questie zone IDs to dungeon maps and matches room names to floors. It checks the local loose map cache for missing objects. The dungeon worker makes no network requests.

The companion writes the resulting names and complete floor PNGs under `$XDG_CACHE_HOME/ds-forever-armada/dungeons/`, or under `~/.cache` by default. The cache key includes the build metadata, both dungeon recipes, the schema version and the locale. Keep this cache private. Each run reuses completed floors, prioritizes the current dungeon and retries missing floors. The Journal can display add-on pages without the cache.

## AppImage

The AppImage includes the native reader and `kit.json`. Respec's Rust art loader builds the kit in the player's private cache. The Python CLI in this directory can extract the recipe's assets for inspection outside the AppImage.

`kit.json` is the byte-exact data-free recipe from `91c027c060e8e23276e984baf8b90d6b9f2d8442`, `companion/app/src/main/assets/harvest/kit.json`. The code checks its SHA-256 before it runs. `KitBuild.kt`, `Db2.kt`, `Blp.kt`, `UiKit.kt`, and `companion/tools/harvest` at that revision define the ported behavior. The project code and recipe follow the repository license. CascLib is MIT licensed. This tool grants no rights to distribute Blizzard art or the game fonts.

## Verify on a Linux host

```sh
PYTHONDONTWRITEBYTECODE=1 python3 armada/harvest/test_harvest.py -v
```

The test creates synthetic files. It drives the CLI, checks PNG pixels and font bytes, and checks that a bad CASC content key cannot publish a pack. The CASC protocol fixture does not substitute for a native CascLib build or a populated installation.
