# Local minimap terrain

`armada/maps/` draws a player-centered, north-up view of the original WoW Forever minimap. It reads your install through `armada/harvest/dsf-casc-read` and decodes visible tiles with Pillow. The API reads the game install without changing it. Keep the game files, the loose CASC cache, and any saved frames private.

## Use the runtime API

Build the native helper using `armada/harvest/build-native.sh`. Pass `open_terrain()` the directory containing `.build.info` and `Data/`, not `_forever_/`. The helper defaults to `armada/harvest/dsf-casc-read`. Pass `helper=` to use a different location. The optional `cache=` points to an existing loose CASC cache, not `Data/indices`. The default API does not download missing objects. The companion enables `fetch_missing=True` to retrieve supported objects into the private loose CASC cache. A streamed install can still be missing the files needed for terrain.

Pass the bundled DS Forever `worldmap.json` as `recipe=` to use `MapState.map_id` with `MapState.position`. The recipe contains map IDs and coordinates, not terrain. The companion reads terrain from the selected game installation.

Open one session per install on a worker thread. Reuse the session across position updates. `render()` is synchronous and can read CASC on a cache miss, so keep it out of the GTK draw callback. Use the last completed frame there. Discard frames from stale positions or map IDs.

```python
from maps import TerrainError, WorldPoint, open_terrain  # on Armada's script path

with open_terrain(install, recipe=recipe, helper=helper) as terrain:
	frame = terrain.render(map_id, *position, (width, height), yards_across=400)
	if frame is not None:
		image = frame.image
		marker = terrain.project(map_id, marker_x, marker_y)
		marker_pixel = frame.pixel(marker) if marker is not None else None
```

`position` and marker coordinates use fractions in `[0, 1]`, east and south respectively. Use `frame.image` as the Pillow RGBA image at the requested size. `frame.pixel()` returns coordinates in those same pixels. It returns `None` for a point on another continent. If you have the upstream add-on's `cont`, `wx`, and `wy` fields instead, call `render_world(WorldPoint(cont, wx, wy), (width, height))`. That path does not require a recipe. `wx` is north and `wy` is west, in world yards.

`render()` and `render_world()` return `None` if they cannot draw any visible tiles. An unknown or composite UiMap ID also returns `None`. Holes in a partial frame are transparent. Catch `TerrainError` for helper, table, and decode errors and keep the placeholder when terrain is unavailable. Invalid viewport sizes raise `ValueError`. The viewport is at most 2048 pixels and four ADTs on each axis.

## Source anchors and scope

The files below are from `91c027c06`, under `companion/app/src/main/java/com/jrees/wowcompanion/`:

- `MapHarvest.kt` (`DB_MAP`, `MAP_WDT`, `maidMinimap`) and `MapHarvestSteps.kt` (`MINIMAP`) read WDC5 `Map.db2` field 21, then the eighth uint32 of each row-major MAID entry. WDT stores the `MAID` tag as `DIAM` on disk.
- `WorldMapModel.kt` (`World.wx`, `World.wy`) and `MapView.kt` (the `MinimapTiles.get` draw loop) project the recipe's world rectangles onto the ADT grid. Column is `32 - worldWest / 533.33333`; row is `32 - worldNorth / 533.33333`.
- `MinimapTiles.kt` and `MapHarvestSteps.kt` (`MINIMAP`) use opaque terrain at 512 pixels per ADT. This port decodes on demand in a bounded in-memory tile cache. It does not recreate the Android disk cache or water recoloring.
- `companion/app/src/main/assets/companion/addons/WowCompanion/Map.lua` (`collectMap`, `collectPos`) defines the live position fields.

This path covers outdoor terrain where an install provides WDT minimap references and readable tiles. It does not draw painted world maps, exploration overlays, or building floor maps. Tests use generated WDC5, WDT, and BLP2 files and the native helper's stdio protocol. The physical in-game test still needs a character in the world.

```sh
PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s armada/tests -p test_maps.py -v
```
