//! Background image work for the UI: thumbnail generation, decoding thumbnails and full-size
//! photos into textures. Everything heavy runs on worker threads; results arrive by channel.

use captura_core::{pipeline, thumbs, Library, Photo};
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use image::RgbaImage;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

const GRID_TEX_H: u32 = 400;
const PREVIEW_LONG: u32 = 2560;
const MAX_TEX: u32 = 8192;
const MAX_THUMB_TEX: usize = 500;

pub fn to_color(img: &RgbaImage) -> ColorImage { ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()) }

// ---------------- thumbnail generation queue ----------------
#[derive(Default)]
struct Q { items: VecDeque<String>, queued: HashSet<String>, failed: HashSet<String> }

/// Renders missing thumbnails with a few worker threads; visible photos can jump the queue.
pub struct ThumbQueue {
    q: Arc<(Mutex<Q>, Condvar)>,
    pub done: Arc<AtomicUsize>,
    pub total: Arc<AtomicUsize>,
    finished: Receiver<String>,
}

impl ThumbQueue {
    pub fn new(lib: Arc<Library>, ctx: egui::Context) -> ThumbQueue {
        let q = Arc::new((Mutex::new(Q::default()), Condvar::new()));
        let (done, total) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (tx, rx) = channel::<String>();
        for _ in 0..3 {
            let (q, lib, tx, ctx, done, total) = (q.clone(), lib.clone(), tx.clone(), ctx.clone(), done.clone(), total.clone());
            thread::spawn(move || loop {
                let id = {
                    let (m, cv) = &*q;
                    let mut g = m.lock().unwrap();
                    loop { if let Some(id) = g.items.pop_front() { break id; } g = cv.wait(g).unwrap(); }
                };
                let ok = lib.make_thumb(&id).is_ok();
                let (m, _) = &*q;
                {
                    let mut g = m.lock().unwrap();
                    g.queued.remove(&id);
                    if !ok { g.failed.insert(id.clone()); }
                    if g.items.is_empty() && g.queued.is_empty() { done.store(0, Ordering::SeqCst); total.store(0, Ordering::SeqCst); } else { done.fetch_add(1, Ordering::SeqCst); }
                }
                let _ = tx.send(id);
                ctx.request_repaint();
            });
        }
        ThumbQueue { q, done, total, finished: rx }
    }

    pub fn enqueue(&self, id: &str, front: bool) {
        let (m, cv) = &*self.q;
        let mut g = m.lock().unwrap();
        if g.failed.contains(id) { return; }
        if g.queued.contains(id) {
            if front { if let Some(i) = g.items.iter().position(|x| x == id) { let v = g.items.remove(i).unwrap(); g.items.push_front(v); } }
            return;
        }
        g.queued.insert(id.to_string());
        self.total.fetch_add(1, Ordering::SeqCst);
        if front { g.items.push_front(id.to_string()); } else { g.items.push_back(id.to_string()); }
        cv.notify_one();
    }

    pub fn enqueue_all(&self, ids: Vec<String>) { for id in ids { self.enqueue(&id, false); } }
    /// Ids whose thumbnail finished since the last call.
    pub fn take_finished(&self) -> Vec<String> { self.finished.try_iter().collect() }
    pub fn progress(&self) -> Option<(usize, usize)> { let t = self.total.load(Ordering::SeqCst); (t > 0).then(|| (self.done.load(Ordering::SeqCst), t)) }
}

// ---------------- textures ----------------
enum Job { Thumb { key: String, path: std::path::PathBuf }, Full { key: String, photo: Box<Photo> } }
enum Done { Thumb(String, Option<ColorImage>), Full { key: String, preview: bool, img: Option<(ColorImage, [u32; 2])> } }

pub struct FullTex { pub tex: TextureHandle, pub size: [u32; 2], pub is_preview: bool }

pub struct Imgs {
    lib: Arc<Library>,
    ctx: egui::Context,
    jobs: Sender<Job>,
    done: Receiver<Done>,
    thumbs: HashMap<String, (TextureHandle, u64)>,
    pending: HashSet<String>,
    failed: HashSet<String>,
    full: HashMap<String, (FullTex, u64)>,
    tick: u64,
    bad: Vec<String>,
}

impl Imgs {
    pub fn new(lib: Arc<Library>, ctx: egui::Context) -> Imgs {
        let (jtx, jrx) = channel::<Job>();
        let jrx = Arc::new(Mutex::new(jrx));
        let (dtx, drx) = channel::<Done>();
        for _ in 0..3 {
            let (jrx, dtx, ctx) = (jrx.clone(), dtx.clone(), ctx.clone());
            thread::spawn(move || loop {
                let Ok(job) = jrx.lock().unwrap().recv() else { return };
                match job {
                    Job::Thumb { key, path } => {
                        let img = image::open(&path).ok().map(|i| thumbs::fit_within_h(i.to_rgba8(), GRID_TEX_H)).map(|i| to_color(&i));
                        let _ = dtx.send(Done::Thumb(key, img));
                    }
                    Job::Full { key, photo } => load_full(&key, &photo, &dtx),
                }
                ctx.request_repaint();
            });
        }
        Imgs { lib, ctx, jobs: jtx, done: drx, thumbs: HashMap::new(), pending: HashSet::new(), failed: HashSet::new(), full: HashMap::new(), tick: 0, bad: vec![] }
    }

    /// Drain finished jobs into textures; call once per frame.
    pub fn poll(&mut self) {
        self.tick += 1;
        while let Ok(d) = self.done.try_recv() {
            match d {
                Done::Thumb(key, img) => {
                    self.pending.remove(&key);
                    match img {
                        Some(c) => { let t = self.ctx.load_texture(&key, c, TextureOptions::LINEAR); self.thumbs.insert(key, (t, self.tick)); }
                        // unreadable thumbnail file: remember the photo so the core can regenerate it
                        None => { if let Some(id) = key.split(':').next() { self.bad.push(id.to_string()); } self.failed.insert(key); }
                    }
                }
                Done::Full { key, preview, img } => {
                    if !preview { self.pending.remove(&format!("full:{key}")); }
                    if img.is_none() && !preview { self.failed.insert(key.clone()); }
                    if let Some((c, size)) = img {
                        let opts = TextureOptions::LINEAR;
                        let tex = self.ctx.load_texture(format!("full:{key}:{preview}"), c, opts);
                        self.full.insert(key, (FullTex { tex, size, is_preview: preview }, self.tick));
                    }
                }
            }
        }
        if self.thumbs.len() > MAX_THUMB_TEX {
            let mut v: Vec<_> = self.thumbs.iter().map(|(k, (_, t))| (k.clone(), *t)).collect();
            v.sort_by_key(|x| x.1);
            for (k, _) in v.into_iter().take(self.thumbs.len() - MAX_THUMB_TEX * 4 / 5) { self.thumbs.remove(&k); }
        }
        if self.full.len() > 8 {
            let mut v: Vec<_> = self.full.iter().map(|(k, (_, t))| (k.clone(), *t)).collect();
            v.sort_by_key(|x| x.1);
            for (k, _) in v.into_iter().take(self.full.len() - 8) { self.full.remove(&k); }
        }
    }

    /// Grid/filmstrip texture of a photo, if its thumbnail exists and is decoded.
    pub fn thumb(&mut self, p: &Photo) -> Option<&TextureHandle> {
        let token = p.thumb.as_ref()?;
        let key = format!("{}:{token}", p.id);
        if self.failed.contains(&key) { return None; }
        if self.thumbs.contains_key(&key) {
            let e = self.thumbs.get_mut(&key).unwrap();
            e.1 = self.tick;
            return Some(&e.0);
        }
        if self.pending.insert(key.clone()) { let _ = self.jobs.send(Job::Thumb { key, path: self.lib.thumb_path(&p.id) }); }
        None
    }

    fn full_key(p: &Photo) -> String { format!("{}:{}:{}", p.id, p.edits_v, p.mtime.round() as i64) }

    /// Full-size (preview first, then full resolution) of the photo with its edits applied.
    pub fn full(&mut self, p: &Photo) -> Option<&FullTex> {
        let key = Self::full_key(p);
        if self.failed.contains(&key) { return None; }
        // check "loaded" first: a pending mark left on a loaded entry would block reloading it after eviction
        let loaded = self.full.get(&key).map(|e| !e.0.is_preview).unwrap_or(false);
        if !loaded && self.pending.insert(format!("full:{key}")) {
            let _ = self.jobs.send(Job::Full { key: key.clone(), photo: Box::new(p.clone()) });
        }
        let tick = self.tick;
        self.full.get_mut(&key).map(|e| { e.1 = tick; &e.0 })
    }

    /// Photos whose thumbnail file could not be read since the last call.
    pub fn take_bad(&mut self) -> Vec<String> { std::mem::take(&mut self.bad) }

    /// A thumbnail was rewritten: drop cached failures/textures of that photo so it is read again.
    pub fn forget_thumb(&mut self, id: &str) { let p = format!("{id}:"); self.failed.retain(|k| !k.starts_with(&p)); self.thumbs.retain(|k, _| !k.starts_with(&p)); }

    pub fn failed(&self, p: &Photo) -> bool { self.failed.contains(&Self::full_key(p)) }

    /// Start decoding neighbours of the viewed photo ahead of time.
    pub fn prefetch(&mut self, p: &Photo) { let _ = self.full(p); }
}

fn load_full(key: &str, p: &Photo, tx: &Sender<Done>) {
    let orientation = captura_core::meta::read(std::path::Path::new(&p.path)).orientation;
    let Ok(src) = thumbs::decode_oriented(std::path::Path::new(&p.path), orientation) else {
        let _ = tx.send(Done::Full { key: key.to_string(), preview: false, img: None });
        return;
    };
    let edits = p.edits.as_ref().filter(|e| !e.is_null()).map(pipeline::Edits::from_value).filter(|e| !e.is_identity());
    let render = |max: u32| match &edits { Some(e) => pipeline::render_edited(&src, e, max, false), None => thumbs::fit_within(src.clone(), max) };
    let long = src.width().max(src.height());
    let done = |img: RgbaImage, preview: bool| {
        let _ = tx.send(Done::Full { key: key.to_string(), preview, img: Some((to_color(&img), [img.width(), img.height()])) });
    };
    if long > PREVIEW_LONG { done(render(PREVIEW_LONG), true); }
    done(render(MAX_TEX), false);
}
