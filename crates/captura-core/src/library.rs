//! The photo library: index (`library.json`), folder scan, albums, user data, thumbnails,
//! screenshot saves and exports. Replaces the old local HTTP server; the UI calls it directly.
//! Original photos are only ever read (the one exception: Captura's own screenshots).

use crate::meta;
use crate::model::*;
use crate::thumbs::{self, EditRenderer, THUMB_GEN};
use crate::util::*;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::thread;
use std::time::Duration;

const SKIP_DIRS: &[&str] = &["windows", "winnt", "temp", "tmp", "program files", "program files (x86)", "programdata", "appdata",
    "node_modules", "$recycle.bin", "system volume information", "originals", ".picasaoriginals"];
pub const SETTINGS_KEYS: &[&str] = &["exportDir", "theme", "accent", "thumbSize", "slideSeconds", "wheelZoom", "autoHideBar",
    "thumbShape", "thumbRadius", "gridGap", "showBadges", "viewerFullscreen", "viewerOpacity", "filmstrip",
    "screenshotDir", "afterCapture", "hotkeys", "captureCursor", "trayOnClose", "startWithWindows", "keymap", "language", "mapTiles", "betaUpdates", "autoUpdate"];

struct Inner {
    lib: LibraryFile,
    /// Files opened outside the library (not persisted unless the user changes something).
    temp: std::collections::HashMap<String, Record>,
}

pub struct Snapshot { pub folders: Vec<String>, pub albums: Vec<Album>, pub settings: Extra, pub photos: Vec<Photo>, pub scan: ScanStatus }

pub struct Library {
    inner: Mutex<Inner>,
    scan: Mutex<ScanStatus>,
    scanned_once: Mutex<bool>,
    rescan_again: AtomicBool,
    lib_file: PathBuf,
    thumb_dir: PathBuf,
    saver: Mutex<Sender<()>>,
    renderer: RwLock<Option<Arc<EditRenderer>>>,
}

fn lower(s: &str) -> String { s.to_lowercase() }

impl Library {
    pub fn open(data_dir: &Path) -> Arc<Library> {
        let thumb_dir = data_dir.join("thumbs");
        let _ = fs::create_dir_all(&thumb_dir);
        let lib_file = data_dir.join("library.json");
        let text = fs::read_to_string(&lib_file).ok();
        let parsed = text.as_deref().and_then(|t| serde_json::from_str::<LibraryFile>(t).ok());
        if parsed.as_ref().map(|l| l.version != 1).unwrap_or(true) && text.is_some_and(|t| !t.trim().is_empty()) {
            // a file the typed model cannot read (or another version) would be overwritten by the reset below: keep a copy
            let _ = fs::copy(&lib_file, data_dir.join(format!("library.json.broken-{}", now_ms() as u64)));
        }
        let mut lib: LibraryFile = parsed.unwrap_or_default();
        if !lib_file.exists() || lib.version != 1 || (lib.folders.is_empty() && lib.photos.is_empty() && lib.settings.is_empty()) {
            let pics = dirs_next::picture_dir().filter(|p| p.exists());
            let base = pics.clone().or_else(dirs_next::home_dir).unwrap_or_default();
            lib = LibraryFile { folders: pics.map(|p| vec![p.to_string_lossy().to_string()]).unwrap_or_default(), ..Default::default() };
            lib.settings.insert("exportDir".into(), json!(base.join("Captura Exports").to_string_lossy()));
        }
        let (tx, rx) = channel::<()>();
        let me = Arc::new(Library {
            inner: Mutex::new(Inner { lib, temp: Default::default() }), scan: Mutex::new(ScanStatus::default()),
            scanned_once: Mutex::new(false), rescan_again: AtomicBool::new(false), lib_file, thumb_dir, saver: Mutex::new(tx), renderer: RwLock::new(Some(Arc::new(|img, e| crate::pipeline::render_thumb(img, e, thumbs::THUMB_H, thumbs::THUMB_MAX_W)))),
        });
        // debounced saver; ends when the library is dropped
        let weak: Weak<Library> = Arc::downgrade(&me);
        thread::spawn(move || {
            while rx.recv().is_ok() {
                thread::sleep(Duration::from_millis(400));
                while rx.try_recv().is_ok() {}
                match weak.upgrade() { Some(l) => l.flush(), None => break }
            }
        });
        me
    }

    fn save(&self) { let _ = self.saver.lock().unwrap().send(()); }

    /// Write `library.json` now (atomic: temp file + rename).
    pub fn flush(&self) {
        let text = serde_json::to_string(&self.inner.lock().unwrap().lib).unwrap_or_default();
        let tmp = self.lib_file.with_extension("json.tmp");
        if fs::write(&tmp, text).is_ok() { let _ = fs::rename(&tmp, &self.lib_file); }
    }

    /// Replace the edit renderer used for thumbnails of edited photos (defaults to `pipeline`).
    pub fn set_edit_renderer(&self, r: Arc<EditRenderer>) { *self.renderer.write().unwrap() = Some(r); }

    // ---------- records ----------
    fn build_record(file: &Path, md: &fs::Metadata, root: &str, prev: Option<&Record>) -> Record {
        let path = file.to_string_lossy().to_string();
        let m = meta::read(file);
        let rotated = (5..=8).contains(&m.orientation);
        let taken_ts = m.taken.as_deref().and_then(meta::exif_date_to_ts);
        let camera = {
            let (make, model) = (m.make.clone().unwrap_or_default(), m.model.clone().unwrap_or_default());
            let c = if !make.is_empty() && lower(&model).starts_with(&lower(make.split(' ').next().unwrap_or(""))) { model } else { format!("{make} {model}") };
            Some(c.trim().to_string()).filter(|c| !c.is_empty())
        };
        let nz = |v: Option<f64>| v.filter(|x| *x != 0.0);
        Record {
            id: id_for(&path), path, root: root.to_string(),
            folder: file.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
            name: file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            ext: format!(".{}", file.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase()),
            size: md.len(), mtime: mtime_ms(md),
            w: if rotated { m.height } else { m.width }, h: if rotated { m.width } else { m.height },
            ts: taken_ts.unwrap_or_else(|| mtime_ms(md)), dated: taken_ts.is_some(),
            camera, lens: m.lens, iso: nz(m.iso), fnumber: nz(m.fnumber), exposure: nz(m.exposure), focal: nz(m.focal),
            gps: m.gps.map(|(lat, lon)| Gps { lat, lon }),
            loose: false,
            user: prev.map(|p| p.user.clone()).unwrap_or_default(),
            extra: Default::default(),
        }
    }

    fn thumb_valid(r: &Record) -> bool {
        r.user.thumb.as_ref().map(|t| t.mtime == r.mtime && t.v == r.user.edits_v && t.g == THUMB_GEN).unwrap_or(false)
    }

    fn public(r: &Record) -> Photo {
        let u = &r.user;
        Photo {
            id: r.id.clone(), path: r.path.clone(), root: r.root.clone(), folder: r.folder.clone(), name: r.name.clone(), ext: r.ext.clone(),
            size: r.size, mtime: r.mtime, w: r.w, h: r.h, ts: r.ts, dated: r.dated, camera: r.camera.clone(), lens: r.lens.clone(),
            iso: r.iso, fnumber: r.fnumber, exposure: r.exposure, focal: r.focal, gps: r.gps.clone(), loose: r.loose,
            star: u.star, hidden: u.hidden, caption: u.caption.clone(), tags: u.tags.clone(), albums: u.albums.clone(),
            edits: u.edits.clone(), edits_v: u.edits_v, hash: u.hash.clone(), captured: u.captured,
            thumb: Self::thumb_valid(r).then(|| format!("{THUMB_GEN}-{}-{}", u.edits_v, r.mtime.round() as i64)),
        }
    }

    fn record(inner: &Inner, id: &str) -> Option<Record> { inner.lib.photos.get(id).or_else(|| inner.temp.get(id)).cloned() }

    pub fn get_photo(&self, id: &str) -> Option<Photo> { Self::record(&self.inner.lock().unwrap(), id).map(|r| Self::public(&r)) }
    pub fn settings(&self) -> Extra { self.inner.lock().unwrap().lib.settings.clone() }
    pub fn folders(&self) -> Vec<String> { self.inner.lock().unwrap().lib.folders.clone() }
    pub fn albums(&self) -> Vec<Album> { self.inner.lock().unwrap().lib.albums.clone() }
    pub fn thumb_path(&self, id: &str) -> PathBuf { self.thumb_dir.join(format!("{id}.jpg")) }

    /// Everything the library screen needs (loose files are not part of the library).
    pub fn snapshot(&self) -> Snapshot {
        let g = self.inner.lock().unwrap();
        Snapshot {
            folders: g.lib.folders.clone(), albums: g.lib.albums.clone(), settings: g.lib.settings.clone(),
            photos: g.lib.photos.values().filter(|r| !r.loose).map(Self::public).collect(), scan: self.scan_status(),
        }
    }

    // ---------- settings ----------
    /// Merge known setting keys (`null` removes one); returns the new settings.
    pub fn patch_settings(&self, patch: &Extra) -> Extra {
        let mut g = self.inner.lock().unwrap();
        for k in SETTINGS_KEYS {
            if let Some(v) = patch.get(*k) {
                if v.is_null() { g.lib.settings.remove(*k); } else { g.lib.settings.insert((*k).into(), v.clone()); }
            }
        }
        let out = g.lib.settings.clone();
        drop(g);
        self.save();
        out
    }

    // ---------- folders ----------
    pub fn add_folder(self: &Arc<Self>, dir: &Path) -> Result<Vec<String>, String> {
        if dir.as_os_str().is_empty() || !dir.is_dir() { return Err("Folder not found".into()); }
        let abs = dir.to_string_lossy().to_string();
        let folders = {
            let mut g = self.inner.lock().unwrap();
            if let Some(r) = g.lib.folders.iter().find(|r| inside(&abs, r)) { return Err(format!("Already watched inside {r}")); }
            g.lib.folders.retain(|r| !inside(r, &abs));
            g.lib.folders.push(abs);
            g.lib.folders.clone()
        };
        self.save();
        self.rescan();
        Ok(folders)
    }

    /// Stop watching a folder and forget its photos (the files stay untouched).
    pub fn remove_folder(&self, root: &str) -> Vec<String> {
        let mut g = self.inner.lock().unwrap();
        g.lib.folders.retain(|r| r != root);
        g.lib.photos.retain(|_, p| p.root != root);
        let out = g.lib.folders.clone();
        drop(g);
        self.save();
        out
    }

    pub fn ensure_folder(&self, dir: &Path) {
        let abs = dir.to_string_lossy().to_string();
        let mut g = self.inner.lock().unwrap();
        if !g.lib.folders.iter().any(|r| inside(&abs, r)) { g.lib.folders.push(abs); drop(g); self.save(); }
    }

    // ---------- albums ----------
    pub fn create_album(&self, name: &str, ids: &[String]) -> Album {
        let a = Album { id: new_id(), name: if name.is_empty() { "New album".into() } else { name.chars().take(120).collect() }, created: now_ms(), ..Default::default() };
        let mut g = self.inner.lock().unwrap();
        g.lib.albums.push(a.clone());
        for id in ids { if let Some(p) = g.lib.photos.get_mut(id) { push_unique(&mut p.user.albums, a.id.clone()); } }
        drop(g);
        self.save();
        a
    }

    /// `cover`: `None` keeps it, `Some(Value::Null)` clears it.
    pub fn update_album(&self, id: &str, name: Option<&str>, cover: Option<Value>) -> Option<Album> {
        let mut g = self.inner.lock().unwrap();
        let a = g.lib.albums.iter_mut().find(|a| a.id == id)?;
        if let Some(n) = name { a.name = n.chars().take(120).collect(); }
        if let Some(c) = cover { a.cover = Some(c).filter(|c| !c.is_null()); }
        let out = a.clone();
        drop(g);
        self.save();
        Some(out)
    }

    pub fn delete_album(&self, id: &str) -> bool {
        let mut g = self.inner.lock().unwrap();
        let Some(pos) = g.lib.albums.iter().position(|a| a.id == id) else { return false };
        g.lib.albums.remove(pos);
        for p in g.lib.photos.values_mut() { p.user.albums.retain(|x| x != id); }
        drop(g);
        self.save();
        true
    }

    // ---------- user data ----------
    pub fn patch_photos(&self, ids: &[String], patch: &PhotoPatch) -> Vec<Photo> {
        let mut out = vec![];
        let mut g = self.inner.lock().unwrap();
        for id in ids {
            if !g.lib.photos.contains_key(id) {
                // a file opened from outside the library: keep it as a loose record from now on
                let Some(mut t) = g.temp.remove(id) else { continue };
                t.loose = true;
                g.lib.photos.insert(id.clone(), t);
            }
            let u = &mut g.lib.photos.get_mut(id).unwrap().user;
            if let Some(v) = patch.star { u.star = v; }
            if let Some(v) = patch.hidden { u.hidden = v; }
            if let Some(v) = &patch.caption { u.caption = v.chars().take(2000).collect(); }
            if let Some(v) = &patch.tags {
                let mut seen = HashSet::new();
                u.tags = v.iter().map(|x| x.trim().to_string()).filter(|x| !x.is_empty() && seen.insert(x.clone())).take(64).collect();
            }
            if let Some(t) = &patch.add_tag { push_unique(&mut u.tags, t.trim().to_string()); }
            if let Some(a) = &patch.add_album { push_unique(&mut u.albums, a.clone()); }
            if let Some(a) = &patch.remove_album { u.albums.retain(|x| x != a); }
            if let Some(e) = &patch.edits { u.edits = Some(e.clone()).filter(|e| !e.is_null()); u.edits_v += 1; }
            out.push(Self::public(&g.lib.photos[id]));
        }
        drop(g);
        self.save();
        out
    }

    /// Move a photo to the Recycle Bin and drop it from the index.
    pub fn trash_photo(&self, id: &str) -> bool {
        let Some(p) = self.get_photo(id) else { return false };
        if !trash_file(Path::new(&p.path)) { return false; }
        let mut g = self.inner.lock().unwrap();
        g.lib.photos.remove(id);
        g.temp.remove(id);
        drop(g);
        let _ = fs::remove_file(self.thumb_path(id));
        self.save();
        true
    }

    // ---------- new files ----------
    /// Index one new or changed file (captures, editor saves). Outside watched folders → `loose`.
    pub fn add_file_record(&self, file: &Path, captured: bool) -> Option<Record> {
        let md = fs::metadata(file).ok()?;
        let path = file.to_string_lossy().to_string();
        let id = id_for(&path);
        let prev = Self::record(&self.inner.lock().unwrap(), &id);
        let root = self.inner.lock().unwrap().lib.folders.iter().find(|r| inside(&path, r)).cloned().unwrap_or_default();
        let mut rec = Self::build_record(file, &md, &root, prev.as_ref());
        rec.loose = root.is_empty();
        if captured { rec.user.captured = true; }
        let mut g = self.inner.lock().unwrap();
        g.lib.photos.insert(id.clone(), rec.clone());
        g.temp.remove(&id);
        drop(g);
        self.save();
        Some(rec)
    }

    /// A fresh screenshot: watch its folder and index the file.
    pub fn add_capture(&self, file: &Path, base: &Path) -> Option<Photo> {
        self.ensure_folder(base);
        self.add_file_record(file, true).map(|r| Self::public(&r))
    }

    /// Save an annotated screenshot (PNG bytes). Overwrites only Captura's own PNG screenshots
    /// when asked; otherwise writes `<name> (edited).png` next to the source. Never touches other originals.
    pub fn save_annotation(&self, id: &str, png: &[u8], overwrite: bool) -> Result<(PathBuf, bool, Option<Photo>), String> {
        let p = self.get_photo(id).ok_or("No photo")?;
        if png.len() < 4 || &png[1..4] != b"PNG" { return Err("PNG expected".into()); }
        let overwrite = overwrite && p.captured && p.ext == ".png";
        let file = if overwrite { PathBuf::from(&p.path) } else {
            let stem = Path::new(&p.name).file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or(p.name.clone());
            unique_file(Path::new(&p.folder), &format!("{} (edited)", strip_edited(&stem)), ".png")
        };
        fs::write(&file, png).map_err(|e| format!("Save failed: {e}"))?;
        let rec = self.add_file_record(&file, true);
        Ok((file, overwrite, rec.map(|r| Self::public(&r))))
    }

    /// Write an exported image (already encoded) into the export folder.
    pub fn export(&self, bytes: &[u8], name: &str, format: &str, dir: Option<&Path>) -> Result<PathBuf, String> {
        let name: String = name.chars().map(|c| if "<>:\"/\\|?*".contains(c) || (c as u32) < 32 { '_' } else { c }).take(150).collect();
        let ext = match format { "png" => ".png", "webp" => ".webp", _ => ".jpg" };
        let dir = match dir.filter(|d| !d.as_os_str().is_empty()) {
            Some(d) => d.to_path_buf(),
            None => PathBuf::from(self.settings().get("exportDir").and_then(|v| v.as_str()).unwrap_or("")),
        };
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let file = unique_file(&dir, if name.is_empty() { "export" } else { &name }, ext);
        fs::write(&file, bytes).map_err(|e| format!("Export failed: {e}"))?;
        Ok(file)
    }

    // ---------- scanning ----------
    pub fn scan_status(&self) -> ScanStatus { self.scan.lock().unwrap().clone() }

    /// First open of the library window triggers one scan per run.
    pub fn scan_once(self: &Arc<Self>) {
        let mut done = self.scanned_once.lock().unwrap();
        if !*done { *done = true; self.rescan(); }
    }

    /// Scan every watched folder in the background; `scan_status().version` grows when finished.
    pub fn rescan(self: &Arc<Self>) {
        {
            let mut sc = self.scan.lock().unwrap();
            // a folder added mid-scan is not in the running scan's roots: scan again afterwards
            if sc.running { self.rescan_again.store(true, Ordering::SeqCst); return; }
            *sc = ScanStatus { running: true, version: sc.version, ..Default::default() };
        }
        let me = self.clone();
        thread::spawn(move || {
            let roots = me.folders();
            for root in &roots {
                me.scan.lock().unwrap().root = root.clone();
                let mut seen = HashSet::new();
                if me.walk(Path::new(root), root, &mut seen) {
                    me.inner.lock().unwrap().lib.photos.retain(|id, p| p.root != *root || seen.contains(id));
                }
            }
            {
                let mut g = me.inner.lock().unwrap();
                let roots: HashSet<String> = g.lib.folders.iter().cloned().collect();
                g.lib.photos.retain(|_, p| p.loose || roots.contains(&p.root));
                g.lib.scanned_at = Some(now_ms());
            }
            me.save();
            {
                let mut sc = me.scan.lock().unwrap();
                sc.running = false;
                sc.root.clear();
                sc.version += 1;
            }
            if me.rescan_again.swap(false, Ordering::SeqCst) { me.rescan(); }
        });
    }

    fn walk(&self, dir: &Path, root: &str, seen: &mut HashSet<String>) -> bool {
        let Ok(rd) = fs::read_dir(dir) else { return false };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if ft.is_dir() {
                if name.starts_with('.') || SKIP_DIRS.contains(&name.to_lowercase().as_str()) { continue; }
                self.walk(&p, root, seen);
            } else if ft.is_file() && is_image(&p) {
                self.scan.lock().unwrap().found += 1;
                if let Ok(md) = e.metadata() {
                    if md.len() >= 1024 {
                        let id = id_for(&p.to_string_lossy());
                        let prev = self.inner.lock().unwrap().lib.photos.get(&id).cloned();
                        let unchanged = prev.as_ref().map(|x| x.mtime == mtime_ms(&md) && x.size == md.len() && !x.loose).unwrap_or(false);
                        if !unchanged {
                            let rec = Self::build_record(&p, &md, root, prev.as_ref());
                            self.inner.lock().unwrap().lib.photos.insert(id.clone(), rec);
                        }
                        seen.insert(id);
                    }
                }
                self.scan.lock().unwrap().done += 1;
            }
        }
        true
    }

    // ---------- opened from Explorer ----------
    /// All images next to `file`, in natural order, for the standalone viewer.
    pub fn browse(&self, file: &Path) -> Option<Browse> {
        if !is_image(file) || !file.exists() { return None; }
        let dir = file.parent().unwrap_or(Path::new("")).to_path_buf();
        let mut files: Vec<PathBuf> = fs::read_dir(&dir).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && is_image(p)).collect()).unwrap_or_default();
        files.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
        let mut list = vec![];
        for fp in files {
            let id = id_for(&fp.to_string_lossy());
            let Ok(md) = fs::metadata(&fp) else { continue };
            let same = |x: &Record| x.mtime == mtime_ms(&md) && x.size == md.len();
            let (known, tmp) = { let g = self.inner.lock().unwrap(); (g.lib.photos.get(&id).cloned(), g.temp.get(&id).cloned()) };
            if let Some(k) = known.as_ref().filter(|k| same(k)) { list.push(Self::public(k)); continue; }
            if let Some(t) = tmp.as_ref().filter(|t| same(t)) { list.push(Self::public(t)); continue; }
            let root = known.as_ref().map(|k| k.root.clone()).unwrap_or_default();
            let mut rec = Self::build_record(&fp, &md, &root, known.as_ref().or(tmp.as_ref()));
            let mut g = self.inner.lock().unwrap();
            if let Some(k) = known { rec.loose = k.loose; g.lib.photos.insert(id, rec.clone()); } else { g.temp.insert(id, rec.clone()); }
            drop(g);
            list.push(Self::public(&rec));
        }
        let me = lower(&file.to_string_lossy());
        let index = list.iter().position(|p| lower(&p.path) == me).unwrap_or(0);
        let folder = dir.to_string_lossy().to_string();
        let in_library = self.inner.lock().unwrap().lib.folders.iter().any(|r| inside(&folder, r));
        Some(Browse { folder, index, in_library, photos: list })
    }

    // ---------- thumbnails ----------
    /// Photos (not hidden ones are included too) whose thumbnail is missing or stale.
    pub fn pending_thumbs(&self) -> Vec<String> {
        let g = self.inner.lock().unwrap();
        g.lib.photos.values().filter(|r| !r.loose && !Self::thumb_valid(r)).map(|r| r.id.clone()).collect()
    }

    /// Render and store the thumbnail of one photo (also fills the duplicate hash and, if the
    /// header lacked it, the pixel size). Safe to call from several worker threads.
    pub fn make_thumb(&self, id: &str) -> Result<(), String> {
        let rec = Self::record(&self.inner.lock().unwrap(), id).ok_or("No photo")?;
        let orientation = meta::read(Path::new(&rec.path)).orientation;
        let renderer = self.renderer.read().unwrap().clone();
        let t = thumbs::render(Path::new(&rec.path), orientation, rec.user.edits.as_ref(), rec.user.hash.is_none(), renderer.as_deref())?;
        fs::write(self.thumb_path(id), &t.jpeg).map_err(|e| e.to_string())?;
        let mut g = self.inner.lock().unwrap();
        let Inner { lib, temp } = &mut *g;
        let Some(r) = lib.photos.get_mut(id).or_else(|| temp.get_mut(id)) else { return Err("No photo".into()) };
        if r.user.edits_v != rec.user.edits_v { return Ok(()); } // edited meanwhile: a newer render is queued
        r.user.thumb = Some(ThumbInfo { v: rec.user.edits_v, mtime: r.mtime, g: THUMB_GEN });
        if let Some(h) = t.hash { r.user.hash = Some(h); }
        drop(g);
        self.save();
        Ok(())
    }
}

fn push_unique(v: &mut Vec<String>, x: String) { if !v.contains(&x) { v.push(x); } }

fn strip_edited(stem: &str) -> String {
    match stem.rfind(" (edited") { Some(i) if stem.ends_with(')') => stem[..i].to_string(), _ => stem.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};
    use std::time::Instant;

    fn noisy(w: u32, h: u32) -> RgbImage {
        RgbImage::from_fn(w, h, |x, y| Rgb([(x * 7 + y * 3) as u8, (x ^ y) as u8, (x * y) as u8]))
    }

    fn wait_scan(lib: &Arc<Library>) {
        let t = Instant::now();
        while lib.scan_status().running || lib.scan_status().version == 0 {
            assert!(t.elapsed() < Duration::from_secs(20), "scan timeout");
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn setup() -> (tempfile::TempDir, tempfile::TempDir, Arc<Library>) {
        let (data, pics) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let lib = Library::open(data.path());
        for f in lib.folders() { lib.remove_folder(&f); }
        (data, pics, lib)
    }

    #[test]
    fn scan_thumb_patch_roundtrip() {
        let (data, pics, lib) = setup();
        noisy(2000, 1000).save(pics.path().join("IMG 10.jpg")).unwrap();
        noisy(400, 600).save(pics.path().join("IMG 2.png")).unwrap();
        fs::write(pics.path().join("tiny.png"), b"x").unwrap();
        lib.add_folder(pics.path()).unwrap();
        wait_scan(&lib);
        let snap = lib.snapshot();
        assert_eq!(snap.photos.len(), 2, "tiny files are skipped");
        let wide = snap.photos.iter().find(|p| p.name == "IMG 10.jpg").unwrap();
        assert_eq!((wide.w, wide.h), (2000, 1000));
        assert!(wide.thumb.is_none());
        assert_eq!(lib.pending_thumbs().len(), 2);

        for id in lib.pending_thumbs() { lib.make_thumb(&id).unwrap(); }
        assert!(lib.pending_thumbs().is_empty());
        let wide = lib.get_photo(&wide.id).unwrap();
        assert!(wide.thumb.is_some() && wide.hash.as_deref().map(str::len) == Some(16));
        let t = image::open(lib.thumb_path(&wide.id)).unwrap();
        assert_eq!((t.width(), t.height()), (1200, 600)); // 600 px tall, 2:1
        let tall = lib.snapshot().photos.into_iter().find(|p| p.name == "IMG 2.png").unwrap();
        assert_eq!(image::open(lib.thumb_path(&tall.id)).unwrap().height(), 600);

        // user data survives, edits invalidate the thumbnail
        let out = lib.patch_photos(&[wide.id.clone()], &PhotoPatch { star: Some(true), add_tag: Some(" trip ".into()), ..Default::default() });
        assert!(out[0].star && out[0].tags == ["trip"] && out[0].thumb.is_some());
        let out = lib.patch_photos(&[wide.id.clone()], &PhotoPatch { edits: Some(json!({ "rot": 1 })), ..Default::default() });
        assert!(out[0].thumb.is_none() && out[0].edits_v == 1);
        lib.make_thumb(&wide.id).unwrap();
        assert_eq!(image::open(lib.thumb_path(&wide.id)).unwrap().height(), 600); // rotated: now 1:2

        // persisted file reloads with the same data, and a rescan keeps user data
        lib.flush();
        let again = Library::open(data.path());
        let p = again.get_photo(&wide.id).unwrap();
        assert!(p.star && p.edits_v == 1 && p.thumb.is_some());
        again.rescan();
        wait_scan(&again);
        assert!(again.get_photo(&wide.id).unwrap().star);
    }

    #[test]
    fn rescan_drops_deleted_files_and_albums_work() {
        let (_d, pics, lib) = setup();
        let f = pics.path().join("a.jpg");
        noisy(300, 200).save(&f).unwrap();
        lib.add_folder(pics.path()).unwrap();
        wait_scan(&lib);
        let id = lib.snapshot().photos[0].id.clone();
        let al = lib.create_album("Trip", &[id.clone()]);
        assert_eq!(lib.get_photo(&id).unwrap().albums, [al.id.clone()]);
        assert_eq!(lib.update_album(&al.id, Some("Holiday"), None).unwrap().name, "Holiday");
        assert!(lib.delete_album(&al.id));
        assert!(lib.get_photo(&id).unwrap().albums.is_empty());
        fs::remove_file(&f).unwrap();
        lib.rescan();
        let v = lib.scan_status().version;
        while lib.scan_status().running || lib.scan_status().version == v { thread::sleep(Duration::from_millis(20)); }
        assert!(lib.snapshot().photos.is_empty());
        assert!(lib.add_folder(pics.path()).unwrap_err().starts_with("Already watched"));
        assert!(lib.add_folder(&pics.path().join("nope")).is_err());
    }

    #[test]
    fn annotation_never_overwrites_normal_photos() {
        let (_d, pics, lib) = setup();
        let f = pics.path().join("shot.png");
        noisy(300, 200).save(&f).unwrap();
        let png = fs::read(&f).unwrap();
        lib.add_folder(pics.path()).unwrap();
        wait_scan(&lib);
        let id = lib.snapshot().photos[0].id.clone();
        let (path, over, _) = lib.save_annotation(&id, &png, true).unwrap();
        assert!(!over && path.file_name().unwrap() == "shot (edited).png");
        assert!(lib.save_annotation(&id, b"nope", false).is_err());
        // a Captura screenshot may be overwritten, and repeated edits do not stack suffixes
        let cap = lib.add_capture(&f, pics.path()).unwrap();
        let (path, over, _) = lib.save_annotation(&cap.id, &png, true).unwrap();
        assert!(over && path == f);
        let (path, _, _) = lib.save_annotation(&cap.id, &png, false).unwrap();
        assert!(path.file_name().unwrap().to_string_lossy().starts_with("shot (edited)"));
    }

    #[test]
    fn reads_the_existing_library_format_and_keeps_unknown_fields() {
        let data = tempfile::tempdir().unwrap();
        let sample = json!({ "version": 1, "folders": ["C:\\Pics"], "albums": [{ "id": "a1", "name": "X", "created": 1.0, "future": 7 }],
            "photos": { "abc": { "id": "abc", "path": "C:\\Pics\\a.jpg", "root": "C:\\Pics", "folder": "C:\\Pics", "name": "a.jpg", "ext": ".jpg",
              "size": 5000, "mtime": 1700000000000.5, "w": 10, "h": 20, "ts": 1.0, "dated": true, "camera": null, "gps": { "lat": 1.5, "lon": 2.5 },
              "user": { "star": true, "edits": null, "editsV": 3, "thumb": { "v": 3, "mtime": 1700000000000.5, "g": 2 }, "futureUser": [1] }, "futureRec": "x" } },
            "settings": { "theme": "light" }, "scannedAt": 5, "futureTop": true });
        fs::write(data.path().join("library.json"), sample.to_string()).unwrap();
        let lib = Library::open(data.path());
        let p = lib.get_photo("abc").unwrap();
        assert!(p.star && p.edits_v == 3 && p.thumb.is_some() && p.gps == Some(Gps { lat: 1.5, lon: 2.5 }));
        lib.flush();
        let back: Value = serde_json::from_str(&fs::read_to_string(data.path().join("library.json")).unwrap()).unwrap();
        assert_eq!(back["futureTop"], true);
        assert_eq!(back["albums"][0]["future"], 7);
        assert_eq!(back["photos"]["abc"]["futureRec"], "x");
        assert_eq!(back["photos"]["abc"]["user"]["futureUser"], json!([1]));
        assert_eq!(back["settings"]["theme"], "light");
    }

    #[test]
    fn unreadable_library_is_backed_up_before_reset() {
        let data = tempfile::tempdir().unwrap();
        let odd = r#"{"version":1,"folders":[],"photos":{"a":{"id":"a","w":null}},"settings":{}}"#;
        fs::write(data.path().join("library.json"), odd).unwrap();
        let lib = Library::open(data.path());
        lib.flush();
        let backup = fs::read_dir(data.path()).unwrap().flatten().find(|e| e.file_name().to_string_lossy().starts_with("library.json.broken-")).unwrap();
        assert_eq!(fs::read_to_string(backup.path()).unwrap(), odd);
    }
}
