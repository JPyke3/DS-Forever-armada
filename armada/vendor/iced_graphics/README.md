# iced_graphics 0.13.0

Source is the published `iced_graphics` 0.13.0 crate. Armada backports the
upstream damage-sort fix so tiny-skia can present frames whose damage regions
include unbounded clip rectangles. [Upstream fix](https://github.com/iced-rs/iced/commit/f3733a811bb020bdffe2090f0391cecc9d976da0)
