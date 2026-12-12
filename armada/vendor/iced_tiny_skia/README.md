# iced_tiny_skia 0.13.0

Source from the published crate. In src/lib.rs the window scale is applied
after each group's logical transform for both canvas primitives and text.
This keeps translated canvases aligned with images, hit targets and damage
regions when the companion runs with a fractional UI scale.
