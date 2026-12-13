# Local minimap terrain

Respec's [terrain renderer](../src/terrain.rs) draws a player-centered, north-up view of WoW Forever. It reads the selected game installation through `armada/harvest/respec-casc-read`. Armada can fetch supported missing objects into the player's private loose CASC cache.

Respec compiles `worldmap.json` into the executable. The recipe maps UI map IDs and coordinates to the world grid. The renderer reads terrain from the game files.

## Source anchors and scope

The files below are from `91c027c06`, under `companion/app/src/main/java/com/jrees/wowcompanion/`:

- `MapHarvest.kt` (`DB_MAP`, `MAP_WDT`, `maidMinimap`) and `MapHarvestSteps.kt` (`MINIMAP`) read WDC5 `Map.db2` field 21, then the eighth uint32 of each row-major MAID entry. WDT stores the `MAID` tag as `DIAM` on disk.
- `WorldMapModel.kt` (`World.wx`, `World.wy`) and `MapView.kt` (the `MinimapTiles.get` draw loop) project the recipe's world rectangles onto the ADT grid. Column is `32 - worldWest / 533.33333`; row is `32 - worldNorth / 533.33333`.
- `MinimapTiles.kt` and `MapHarvestSteps.kt` (`MINIMAP`) use opaque terrain at 512 pixels per ADT. This port decodes on demand in a bounded in-memory tile cache. It does not recreate the Android disk cache or water recoloring.
- `companion/app/src/main/assets/companion/addons/WowCompanion/Map.lua` (`collectMap`, `collectPos`) defines the live position fields.

This path covers outdoor terrain where an install provides WDT minimap references and readable tiles. It does not draw painted world maps, exploration overlays, or building floor maps.
