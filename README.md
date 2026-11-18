# Whiteboard (白板)

An infinite canvas for sketches, diagrams and sticky notes, as an ai-space app. Written in Rust from end to end: the editor is [egui](https://github.com/emilk/egui) compiled to WebAssembly, the server is [axum](https://github.com/tokio-rs/axum) with SQLite, and both share one core crate for the document, the edits and the SVG export.

## What it does

- **Tools:** select, hand, pen, eraser, arrow, line, text, sticky note, rectangle, ellipse, diamond, triangle. Every tool has a key (V H P E A L T N R O D G).
- **Arrows bind to shapes** they start or end in and follow them when the shapes move; an arrow moved on its own lets go.
- **Editing:** click and shift-click, marquee, move, eight resize handles (shift keeps the ratio), arrow keys nudge, duplicate (⌘D), front and back (`]` `[`), copy, cut and paste between boards, undo and redo (⌘Z, ⇧⌘Z), double-click to write in a shape, on an arrow or on empty canvas.
- **Styles:** eight named colours that read well in light and dark, three fills, three dash styles, four sizes.
- **Boards:** many boards, renamed and deleted from the board menu, saved a moment after every change. Two windows on one board do not overwrite each other: the second is asked which version to keep.
- **Export:** SVG (light or dark), copy as SVG, the board file as JSON; the server exports SVG too (`/api/boards/:id/export.svg`).
- **ai-space:** Chinese and English (中 / EN), system / light / dark theme, the panel's accent colour, a "recent boards" widget, the feedback button and usage time.

## Run

```bash
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked   # the version in Cargo.lock
scripts/build.sh
PORT=9161 bin/whiteboard-server        # http://127.0.0.1:9161, data in data/main.db
scripts/gate.sh                        # formatting, clippy, tests, recorded files
```

Developer notes, the API and deployment are in [AGENTS.md](AGENTS.md).

## Credits

The handwriting font is a GB2312 subset of [LXGW WenKai](https://github.com/lxgw/LxgwWenKai) (SIL Open Font License 1.1, `web/fonts/OFL-LXGWWenKai.txt`); Latin text is drawn in [Shantell Sans](https://github.com/arrowtype/shantell-sans), Informal style (OFL 1.1, `web/fonts/OFL-ShantellSans.txt`).

Freehand strokes use a Rust port of [perfect-freehand](https://github.com/steveruizok/perfect-freehand) by Steve Ruiz (MIT; the notice is in `crates/core/src/freehand.rs`).
