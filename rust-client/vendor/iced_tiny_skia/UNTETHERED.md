Based on the MIT-licensed `iced_tiny_skia` 0.14.1 crates.io source: Iced's
software renderer, which draws the browser client and the desktop one without
a usable GPU.

It repaints only what changed since the last frame. `Layer::damage` compares
the two frames' texts by index and moved both by the *old* one's
transformation. When a message took the index of a canvas (our icons are
canvases, drawn relative to their own corner), its area was marked at the
icon's offset, often outside the window, and the message stayed unpainted
until something else repainted that spot. Now each keeps its own
transformation.

A quad's shadow was painted whole however small the area being repainted, so
where something moved on top of it (the ring around a caller's picture) it grew
darker with every frame, over the card itself too. And a quad that changed
marked only its own area, not its shadow's. Now both keep to, and count, the
shadow's area.

A colour a hair outside 0 to 1, as a theme's derived colours can be, ended the
program. It's now drawn as the nearest one inside.

`src/layer.rs` and `src/engine.rs` differ; their tests run from `rust-client/`
with

    cargo test -p iced_tiny_skia

Iced's main branch has replaced this crate with `vello_cpu`, whose
`Layer::damage` still did the same on 2026-12-30. Retire the copy when we
move to an Iced release that repaints this case correctly.
