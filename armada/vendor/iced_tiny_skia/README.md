# iced_tiny_skia 0.13.0

Source from the published crate. In src/lib.rs the window scale is applied
after each group's logical transform for both canvas primitives and text.
This keeps translated canvases aligned with images, hit targets and damage
regions when the companion runs with a fractional UI scale.

In src/layer.rs each text group uses its own transform when a new group
appears at a different origin. This lets Home redraw the target name when
it replaces the translated Chat icon.

Run the regression test from armada with `cargo test --locked -p iced_tiny_skia`.
