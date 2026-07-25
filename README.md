# Rustic Whiteboard

[![Total downloads](https://img.shields.io/github/downloads/Kagwep/rusticboard/total?label=downloads&color=b7410e)](https://github.com/Kagwep/rusticboard/releases)
[![Latest release](https://img.shields.io/github/v/release/Kagwep/rusticboard?color=2b2420)](https://github.com/Kagwep/rusticboard/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-green.svg)](LICENSE)

A fast, native, Microsoft Whiteboard-style infinite canvas app written in Rust with [egui](https://github.com/emilk/egui).

![logo](assets/icon-256.png)

## Download

Installers for every OS are on the [releases page](https://github.com/Kagwep/rusticboard/releases/latest):

- **Windows**: `rustic-whiteboard-windows-x64.msi`
- **macOS** (Intel + Apple Silicon): `rustic-whiteboard-macos.dmg`
- **Linux**: `rustic-whiteboard-linux-x86_64.AppImage` or the `.deb`

## Features

- **Infinite canvas** — pan and zoom freely (dot grid background)
- **Pen** — smooth freehand ink, adjustable width
- **Highlighter** — translucent wide ink
- **Eraser** — click or sweep to remove whole strokes/objects
- **Shapes** — rectangle, ellipse, triangle, diamond, pentagon, hexagon, line, arrow, double arrow — with optional translucent fill
- **Sticky notes** — draggable, resizable, editable, 6 pastel colors
- **Text** — click-to-place text blocks, adjustable size
- **Images** — paste from clipboard (`Ctrl+V`), Insert menu, or drag & drop files onto the window; move and resize (aspect-locked)
- **Custom colors** — every palette has a full color-picker button
- **Select tool** — click to select, drag to move, corner handle to resize, double-click to edit text, `Del` to delete
- **Undo / Redo** — up to 100 steps
- **Save / Open** — JSON-based `.wboard` files (drag one onto the window to open it)
- **Auto-save** — optional, toggled in *File → Auto-save* with a 30 s / 1 min / 5 min / 10 min interval; writes silently over the board's own file (save it once first), and the setting is remembered between sessions
- **Export** — PNG, SVG, PDF, standalone HTML, or a full ZIP bundle (png + svg + pdf + html + json) via *File → Export*
- **Movable toolbar** — dock it bottom, top, left, or right (grip button or *View → Toolbar position*); remembered between sessions

## UI

- **Menu bar** (top): File / Edit / Insert / View, with file name + status on the right
- **Tool island** (floating, dockable): custom-drawn icon buttons for all tools
- **Options island** (contextual): colors, widths, shape kinds, fill toggle for the active tool
- **Zoom island** (bottom-right): − / % / + / Fit
- **Hint line** (bottom-left): shortcuts for the active tool

## Controls

| Action | Input |
|---|---|
| Pan | Middle-drag, `Space`+drag, scroll wheel, or drag empty space with Select |
| Zoom | `Ctrl`+scroll (centered on cursor), or the zoom island |
| Undo / Redo | `Ctrl+Z` / `Ctrl+Y` (or `Ctrl+Shift+Z`) |
| Save / Save As | `Ctrl+S` / `Ctrl+Shift+S` |
| Open / New | `Ctrl+O` / `Ctrl+N` |
| Paste image or text | `Ctrl+V` |
| Tools | `V` select · `P` pen · `H` highlighter · `E` eraser · `S` shape · `N` note · `T` text |
| Delete selection | `Del` |
| Finish text editing | `Esc` or click elsewhere |

## Building

```sh
cargo run                    # debug build
cargo build --release        # optimized exe in target/release/rustic-whiteboard.exe
cargo run --bin make_icon    # regenerate assets/icon.ico + icon-256.png from assets/logo.svg
```

The Windows exe icon and version info are embedded by `build.rs` (winresource); the window/taskbar icon is loaded from `assets/icon-256.png` at compile time.

## Windows installer

```sh
cargo wix --nocapture   # produces target/wix/rustic-whiteboard-<version>-x86_64.msi
```

Requires [cargo-wix](https://github.com/volks73/cargo-wix) and the WiX Toolset v3. The installer (`wix/main.wxs`):

- installs to *Program Files\Rustic Whiteboard* (configurable during setup)
- creates **Start-menu and desktop shortcuts**
- registers the `.wboard` file association (double-click a board to open it)
- shows the MIT license and uses the app icon in Add/Remove Programs

## License

MIT — see [LICENSE](LICENSE).

## File format

Boards are saved as versioned JSON (`.wboard`); images are embedded as base64. Exports are generated from a single SVG rendering of the board, so PNG/PDF/HTML all match exactly.
