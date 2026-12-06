# iced_wgpu 0.13.5

Source is the published `iced_wgpu` 0.13.5 crate. The compositor checks for
adapters before creating a surface. wgpu 0.19 panics during surface creation
when no backend initializes. Returning an error lets Iced try tiny-skia.
