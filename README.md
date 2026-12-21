<div align="center">

<img src="public/icon.png" width="112" alt="Captura icon">

# Captura

**Your photo library, a fast Picasa-style viewer and a ShareX-style screenshot tool — in one Windows app.**

Native Rust app, drawn on the GPU · 4 MB installer · everything runs locally · your original photos are never modified.

<a href="../../releases"><img src="https://img.shields.io/badge/Download-Windows%20installer%20(4%20MB)-7c8cff?style=for-the-badge&logo=windows&logoColor=white" alt="Download for Windows"></a>

<img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0e0f13?style=flat-square" alt="Windows 10 and 11">
<img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20egui%20%2B%20wgpu-dea584?style=flat-square&logo=rust&logoColor=white" alt="Rust, egui and wgpu">
<img src="https://img.shields.io/badge/languages-EN%20%C2%B7%20ES%20%C2%B7%20FR%20%C2%B7%20RU%20%C2%B7%20ZH-b07cff?style=flat-square" alt="Languages">
<img src="https://img.shields.io/badge/license-MIT-2fbf71?style=flat-square" alt="MIT license">

<br><br>

<img src="docs/images/library.png" width="92%" alt="Captura library">

</div>

---

## ✨ Highlights

<table>
<tr>
<td width="50%" valign="top">

### 🖼️ Library
Watched folders, a month-by-month timeline, favorites, albums, tags and captions.
Find anything by name, place, camera, tag or date. Memories, a Places map and a
duplicate finder that also catches resized copies.

</td>
<td width="50%" valign="top">

### 👁️ Photo viewer
Opens full screen in a blink — cached preview first, full image right after.
Wheel zoom, 1:1, rotate and slideshows. A 3D filmstrip you can grab and fling
to flick through photos. <kbd>F11</kbd> switches to a window. Set it as your **Open with** app in Explorer.

</td>
</tr>
<tr>
<td valign="top">

### 🎨 Non-destructive editor
Auto enhance, light / color / detail sliders, crop & straighten, 17 filters,
before/after compare, copy & paste edits across photos, export to JPEG or PNG.
The preview is rendered on the GPU, so sliders update live.

</td>
<td valign="top">

### 📸 Screen capture
Region with window snapping and a pixel magnifier, active window, full screen,
last region and delayed capture — from global hotkeys, the tray or the app.

</td>
</tr>
<tr>
<td valign="top">

### ✏️ Screenshot editor
Rectangle, ellipse, arrow, freehand, text, speech balloon, step numbers, highlight,
blur, pixelate, magnify, spotlight, smart eraser and crop. Copy, save or **pin to screen**.

</td>
<td valign="top">

### ⚙️ Make it yours
Dark / light / system theme, accent colors, thumbnail shapes (incl. Apple-style
squircle), spacing, viewer behavior, fully remappable keyboard shortcuts and a
built-in update check.

</td>
</tr>
</table>

## 📷 Screenshots

<div align="center">

**Picasa-style photo viewer**

<img src="docs/images/viewer.png" width="88%" alt="Photo viewer">

<br><br>

**Non-destructive editor with a live GPU preview**

<img src="docs/images/editor.png" width="88%" alt="Photo editor">

<br><br>

**Screenshot editor — annotate, redact, highlight**

<img src="docs/images/annotate.png" width="88%" alt="Screenshot editor">

</div>

<table>
<tr>
<td width="50%"><img src="docs/images/settings.png" alt="Appearance settings"><p align="center"><sub>Themes, accents and thumbnail shapes</sub></p></td>
<td width="50%"><img src="docs/images/shortcuts.png" alt="Shortcut editor"><p align="center"><sub>Every shortcut can be remapped</sub></p></td>
</tr>
<tr>
<td width="50%"><img src="docs/images/album.png" alt="Album view"><p align="center"><sub>Albums</sub></p></td>
<td width="50%"><img src="docs/images/library-ru.png" alt="Russian interface"><p align="center"><sub>Five languages — here in Russian</sub></p></td>
</tr>
</table>

## ⌨️ Default shortcuts

| Where | Keys |
| --- | --- |
| Anywhere (global) | <kbd>Ctrl</kbd>+<kbd>PrtSc</kbd> region · <kbd>PrtSc</kbd> full screen · <kbd>Alt</kbd>+<kbd>PrtSc</kbd> active window · <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>PrtSc</kbd> last region |
| Library | <kbd>Ctrl</kbd>+<kbd>K</kbd> search · <kbd>S</kbd> favorite · <kbd>H</kbd> hide · <kbd>Enter</kbd> open · <kbd>F5</kbd> slideshow · <kbd>?</kbd> shortcuts |
| Viewer | <kbd>←</kbd> <kbd>→</kbd> browse · wheel zoom (<kbd>Ctrl</kbd>+wheel browses) · drag the filmstrip to scrub · <kbd>0</kbd> fit · <kbd>1</kbd> 1:1 · <kbd>[</kbd> <kbd>]</kbd> rotate · <kbd>E</kbd> edit · <kbd>F11</kbd> window |
| Screenshot editor | <kbd>V</kbd> <kbd>R</kbd> <kbd>E</kbd> <kbd>A</kbd> <kbd>T</kbd> <kbd>S</kbd> <kbd>U</kbd> <kbd>X</kbd> <kbd>C</kbd> tools · <kbd>Ctrl</kbd>+<kbd>C</kbd> copy · <kbd>Ctrl</kbd>+<kbd>S</kbd> save |

All in-app shortcuts can be changed in **Settings → Shortcuts**; they follow the physical key, so they keep
working with any keyboard layout.

## 📥 Install

1. Download **Captura_&lt;version&gt;_x64-setup.exe** from [Releases](../../releases).
2. Run it — it installs for your user, no admin rights needed.
3. Optional: right-click a photo → **Open with** → **Captura** → *Always* to make it your viewer.

The installer adds a Start menu shortcut and registers Captura in Explorer's **Open with** list
without taking over your current default app. It replaces an older Captura in place and keeps your
library and settings. Closing the window keeps Captura in the tray so the capture hotkeys keep working
(turn this off in Settings). Uninstall from *Settings → Apps*; your library is kept in `%APPDATA%\Captura`.

**Settings → Updates** checks GitHub for new versions; switch on *Install beta versions* to be offered
pre-releases too. The installer is not code-signed, so Windows SmartScreen may warn on first run.

## 🧩 How it's built

```
┌──────────────────────────── Captura.exe (Rust) ────────────────────────────┐
│  captura-app    egui UI on wgpu (DirectX 12) · tray · global hotkeys        │
│                 library · viewer · photo editor · capture overlay ·         │
│                 screenshot editor · pins · update check                     │
│  captura-core   library.json · folder scans · EXIF · thumbnails ·           │
│                 edit pipeline · screen and window capture   (no UI)         │
└─────────────────────────────────────────────────────────────────────────────┘
```

No WebView and no bundled browser: every window is drawn by the app itself on the GPU,
and the photo editor runs its adjustments and filters in a WGSL shader. The whole app is a
single 8 MB executable.

## 🛠️ Build from source

Requires [Rust](https://rustup.rs) 1.90+ with the MSVC toolchain.

```powershell
$env:CARGO_TARGET_DIR = "C:/cap-target"   # short path: the MSVC linker fails on very long paths (LNK1104)
cargo run --release -p captura            # run the app
cargo test --workspace                    # tests
```

Installer (needs [NSIS](https://nsis.sourceforge.io)):

```powershell
cargo build --release -p captura
makensis -DVERSION=<version> "-DEXE=C:\cap-target\release\captura.exe" build\installer.nsi
```

`CAPTURA_DATA=<folder>` runs the app on a separate data folder, handy for testing.
`node scripts/demo-photos.mjs <folder>` renders the demo landscapes used in these screenshots.

<details>
<summary><b>Project layout</b></summary>

| Path | What |
| --- | --- |
| `crates/captura-core/` | library index, scans, EXIF, thumbnails, edit pipeline, capture — no UI |
| `crates/captura-app/src/app.rs` | host: windows, tray, hotkeys, single instance |
| `crates/captura-app/src/library_ui.rs` | library: sidebar, timeline grid, selection |
| `crates/captura-app/src/viewer.rs` | photo viewer, filmstrip and photo editor |
| `crates/captura-app/src/gpu.rs`, `preview.wgsl` | live GPU preview for the editor |
| `crates/captura-app/src/region.rs` | region capture overlay |
| `crates/captura-app/src/shot.rs`, `annot.rs` | screenshot editor and annotations |
| `crates/captura-app/src/settings_ui.rs` | settings dialog |
| `crates/captura-app/src/map.rs`, `tools.rs` | Places map; slideshow, export, collage |
| `crates/captura-app/locales/` | translations (es, fr, ru, zh) |
| `build/installer.nsi` | per-user NSIS installer |
| `src-tauri/`, `public/` | the previous Tauri 2.0 version, kept as a reference |

</details>

---

<div align="center"><sub>Viewer inspired by Picasa 3 · capture workflow inspired by ShareX · all code original</sub></div>
