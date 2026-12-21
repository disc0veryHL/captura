<div align="center">

<img src="public/icon.png" width="112" alt="Captura icon">

# Captura

**Photo library, Picasa-style viewer and ShareX-style screenshot tool — one small, fast Windows app.**

<a href="../../releases/latest"><img src="https://img.shields.io/badge/Download-Captura%202.1%20for%20Windows-7c8cff?style=for-the-badge&logo=windows&logoColor=white" alt="Download Captura for Windows"></a>

<img src="https://img.shields.io/github/v/release/disc0veryHL/captura?style=flat-square&color=7c8cff" alt="Latest release">
<img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0e0f13?style=flat-square" alt="Windows 10 and 11">
<img src="https://img.shields.io/badge/Rust-egui%20%2B%20wgpu-dea584?style=flat-square&logo=rust&logoColor=white" alt="Rust, egui and wgpu">
<img src="https://img.shields.io/badge/languages-EN%20%C2%B7%20ES%20%C2%B7%20FR%20%C2%B7%20RU%20%C2%B7%20ZH-b07cff?style=flat-square" alt="Languages">
<img src="https://img.shields.io/badge/license-MIT-2fbf71?style=flat-square" alt="MIT license">

<br><br>

<img src="docs/images/library.png" width="94%" alt="Captura library">

</div>

<br>

Captura keeps your photos where they already are. Point it at your folders and it builds a fast,
searchable library; open any picture in a full-screen viewer; touch it up without ever changing the
original; and grab, mark up and share screenshots with a single hotkey.

- **Native and light.** One 8 MB executable, 4 MB installer, no runtime to install. Every window is drawn on the GPU.
- **Private.** Everything stays on your PC. No account, no cloud, no telemetry.
- **Safe for your photos.** Edits are stored separately; your originals are never rewritten.

## What it does

### 🖼️ Library
- Watches your folders and shows every photo on a month-by-month timeline
- Favorites, albums, tags, captions and hidden photos
- Search by file name, place, camera, tag or date
- **Memories** — photos from this day in past years
- **Places** — a map of your geotagged photos (map tiles load only when you ask)
- **Duplicates** — finds copies, including resized ones
- Slideshows, export in bulk and photo collages

### 👁️ Viewer
- Opens instantly: a cached preview first, the full image right after
- Wheel zoom, 1:1, fit, rotate
- 3D filmstrip — click a photo, or grab the strip and fling it to flick through
- Full screen or a resizable window (<kbd>F11</kbd>)
- Can be your default **Open with** app in Explorer

<div align="center"><img src="docs/images/viewer.png" width="90%" alt="Photo viewer"></div>

### 🎨 Photo editor
- Auto enhance (*I'm feeling lucky*), light, color, detail and effect sliders with a live histogram
- Crop, straighten, rotate and flip
- 17 filters, from Vivid and Noir to Infrared and Duo-Tone
- Before / after compare, undo / redo, copy and paste edits between photos
- Live GPU preview; export to JPEG or PNG

<div align="center"><img src="docs/images/editor.png" width="90%" alt="Photo editor"></div>

### 📸 Screen capture
- Region (with window snapping and a pixel magnifier), active window, full screen, last region
- Delayed capture for menus and tooltips
- From global hotkeys, the tray icon or the app
- After a capture: copy, open in the editor, notify, save — you choose

### ✏️ Screenshot editor
- Rectangle, ellipse, line, arrow, freehand, text, speech balloon and step numbers
- Highlight, blur, pixelate, magnify, spotlight and a smart eraser
- Crop, copy, save, save a copy or **pin it on top of your screen**

<div align="center"><img src="docs/images/annotate.png" width="90%" alt="Screenshot editor"></div>

### ⚙️ Settings
- Dark, light or system theme, preset accent colors or your own
- Thumbnail shapes — original, square, rounded, Apple-style squircle and more — size and spacing
- Every shortcut can be remapped; shortcuts follow the physical key, so any keyboard layout works
- English, Español, Français, Русский, 中文
- Built-in update check, with an option for beta versions

<table>
<tr>
<td width="50%"><img src="docs/images/settings.png" alt="Appearance settings"><p align="center"><sub>Themes, accents and thumbnail shapes</sub></p></td>
<td width="50%"><img src="docs/images/shortcuts.png" alt="Shortcut editor"><p align="center"><sub>Remappable shortcuts</sub></p></td>
</tr>
<tr>
<td width="50%"><img src="docs/images/album.png" alt="Album view"><p align="center"><sub>Albums</sub></p></td>
<td width="50%"><img src="docs/images/library-ru.png" alt="Russian interface"><p align="center"><sub>Five languages — here in Russian</sub></p></td>
</tr>
</table>

## Default shortcuts

| Where | Keys |
| --- | --- |
| Anywhere | <kbd>Ctrl</kbd>+<kbd>PrtSc</kbd> region · <kbd>PrtSc</kbd> full screen · <kbd>Alt</kbd>+<kbd>PrtSc</kbd> active window · <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>PrtSc</kbd> last region |
| Library | <kbd>Ctrl</kbd>+<kbd>K</kbd> search · <kbd>Enter</kbd> open · <kbd>S</kbd> favorite · <kbd>H</kbd> hide · <kbd>F5</kbd> slideshow · <kbd>?</kbd> all shortcuts |
| Viewer | <kbd>←</kbd> <kbd>→</kbd> previous / next · wheel zoom · <kbd>0</kbd> fit · <kbd>1</kbd> 1:1 · <kbd>[</kbd> <kbd>]</kbd> rotate · <kbd>E</kbd> edit · <kbd>F11</kbd> window |
| Screenshot editor | <kbd>V</kbd> <kbd>R</kbd> <kbd>E</kbd> <kbd>A</kbd> <kbd>T</kbd> <kbd>S</kbd> <kbd>U</kbd> <kbd>X</kbd> <kbd>C</kbd> tools · <kbd>Ctrl</kbd>+<kbd>C</kbd> copy · <kbd>Ctrl</kbd>+<kbd>S</kbd> save |

## Install

1. Download **Captura_&lt;version&gt;_x64-setup.exe** from the [latest release](../../releases/latest).
2. Run it. It installs for your user only — no admin rights needed.
3. Optional: right-click a photo → **Open with** → **Captura** → *Always use this app*.

The installer adds a Start menu shortcut and puts Captura in Explorer's **Open with** list without
taking over your current default app. Installing over an older version keeps your library and settings.

Closing the window keeps Captura in the tray so the capture hotkeys still work (you can turn this off).
Uninstall from *Windows Settings → Apps*; your library stays in `%APPDATA%\Captura`.

> The installer is not code-signed yet, so Windows SmartScreen may show a warning the first time.
> Choose *More info → Run anyway*.

## Build from source

You need [Rust](https://rustup.rs) 1.90 or newer with the MSVC toolchain.

```powershell
git clone https://github.com/disc0veryHL/captura
cd captura
$env:CARGO_TARGET_DIR = "C:/cap-target"   # a short path avoids linker error LNK1104
cargo run --release -p captura
```

Run the tests with `cargo test --workspace`. To build the installer, install [NSIS](https://nsis.sourceforge.io) and run:

```powershell
makensis -DVERSION=<version> "-DEXE=C:\cap-target\release\captura.exe" build\installer.nsi
```

Set `CAPTURA_DATA=<folder>` to run on a separate library while testing.
`node scripts/demo-photos.mjs <folder>` renders the demo photos used in these screenshots.

### How it's put together

| Crate | What it does |
| --- | --- |
| [`captura-core`](crates/captura-core) | Library index, folder scans, EXIF, thumbnails, the edit pipeline and screen capture. No UI. |
| [`captura-app`](crates/captura-app) | The app: [egui](https://github.com/emilk/egui) windows on [wgpu](https://wgpu.rs) (DirectX 12), tray, global hotkeys, the viewer, both editors and the capture overlay. The photo editor runs its adjustments in a WGSL shader. |

All dependencies are MIT, Apache-2.0 or BSD licensed.

## License

MIT. Viewer inspired by Picasa 3, capture workflow inspired by ShareX — all code is original.
