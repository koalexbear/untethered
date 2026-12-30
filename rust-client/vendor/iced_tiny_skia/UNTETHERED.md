Based on the MIT-licensed `iced_tiny_skia` 0.14.1 crates.io source: Iced's
software renderer, which draws the browser client and the desktop one without
a usable GPU.

It repaints only what changed since the last frame. `Layer::damage` compares
the two frames' texts by index and moved both by the *old* one's
transformation. When a message took the index of a canvas (our icons are
canvases, drawn relative to their own corner), its area was marked at the
icon's offset, often outside the window, and the message stayed unpainted
until something else repainted that spot. Now each keeps its own
transformation. Only `src/layer.rs` differs; its tests run from
`rust-client/` with

    cargo test -p iced_tiny_skia

Iced's main branch has replaced this crate with `vello_cpu`, whose
`Layer::damage` still did the same on 2026-12-30. Retire the copy when we
move to an Iced release that repaints this case correctly.
