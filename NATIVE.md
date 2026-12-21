# Captura native (egui + wgpu)

Branch `native-egui`. The Tauri version (`src-tauri/`, `public/`) is untouched and still builds on its own.

## Build and run

```powershell
$env:CARGO_TARGET_DIR = "C:/cap-target"   # short path: the Windows linker fails on very long paths
cargo run --release -p captura            # needs Rust 1.90+ and the MSVC toolchain
cargo test --workspace
```

`CAPTURA_DATA=<folder>` points the app at another data folder (use it to test; the old and new
apps share `%APPDATA%\Captura`, so do not run both at once).

## Installer

NSIS script `build/installer.nsi` (per-user, installs into `%LOCALAPPDATA%\Captura`, replaces the Tauri version in place):

```powershell
cargo build --release -p captura
makensis -DVERSION=2.1.0-beta.2 "-DEXE=C:\cap-target\release\captura.exe" build\installer.nsi
```

The installer is not code-signed, so Windows SmartScreen may warn on first run.

## Updates

Settings → Updates asks the GitHub releases API for newer versions (on start and on demand) and opens the release page. "Install beta versions" also counts pre-releases. Nothing is downloaded or installed by the app itself.

## Layout

- `crates/captura-core`: library.json, scan, EXIF, thumbnails, edit pipeline, screen capture. No UI.
- `crates/captura-app`: egui shell. `app.rs` host (tray, hotkeys, windows), `library_ui.rs`, `viewer.rs`
  (viewer + photo editor), `region.rs` (capture overlay), `shot.rs` + `annot.rs` (screenshot editor),
  `gpu.rs` + `preview.wgsl` (live preview), `map.rs` (Places), `tools.rs` (slideshow, export, collage).

## Known gaps

- AVIF is not decoded. WebP export is not offered.
- Capture overlay on monitors with different DPI is untested.
- Viewer backdrop is opaque (no window transparency).
- Clarity, sharpen and the Glow filter preview on the CPU (they need a blur); everything else is on the GPU.
- Map tiles are only downloaded after the user presses "Load map".
