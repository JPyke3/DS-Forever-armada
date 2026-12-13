# iced_wgpu 0.13.5

Source is the published `iced_wgpu` 0.13.5 crate. The compositor checks for
adapters before creating a surface. wgpu 0.19 panics during surface creation
when no backend initializes. Returning an error lets Iced try tiny-skia.

The raster cache keeps immutable artwork across screen changes. A Thor replay
showed 21 uploads (5.6 MB) on each visit to Start. The idle budget allows one
such menu with room for other icons, up to 64 entries and 8 MiB of RGBA data.
The 2 MiB per-image limit fits the 679 × 678 menu shadow and excludes the
full-size terrain. File-backed images leave the cache when they stop drawing.

Run `cargo test --locked --manifest-path armada/Cargo.toml -p iced_wgpu --lib image::raster`
from the project root.
