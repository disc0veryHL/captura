//! Places: photos with GPS on an OpenStreetMap map. Own small slippy-map: Web Mercator tiles
//! fetched on two background threads, cached on disk. Tiles are only requested after the user
//! switches them on, because every tile request tells the tile server which area is being viewed.

use crate::core::{Cmd, Core};
use crate::i18n::tr;
use crate::ui;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, TextureHandle, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

const TILE: f32 = 256.0;
const MAX_ZOOM: f32 = 18.0;
const USER_AGENT: &str = concat!("Captura/", env!("CARGO_PKG_VERSION"), " (desktop photo library; tile cache)");

type Key = (u32, u32, u32);

struct Tiles { dir: PathBuf, jobs: Sender<Key>, done: Receiver<(Key, Option<egui::ColorImage>)>, tex: HashMap<Key, Option<TextureHandle>>, pending: HashSet<Key> }

#[derive(Default)]
pub struct MapState {
    /// centre as a fraction of the world (0..1 in x and y, Mercator)
    centre: Option<(f64, f64)>,
    zoom: f32,
    fitted_gen: u64,
    tiles: Option<Tiles>,
}

fn to_world(lat: f64, lon: f64) -> (f64, f64) {
    let lat = lat.clamp(-85.0511, 85.0511).to_radians();
    ((lon + 180.0) / 360.0, (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / std::f64::consts::PI) / 2.0)
}

impl Tiles {
    fn new(dir: PathBuf, ctx: egui::Context) -> Tiles {
        let (jtx, jrx) = channel::<Key>();
        let (dtx, drx) = channel();
        let jrx = Arc::new(Mutex::new(jrx));
        let agent = native_tls::TlsConnector::new().ok().map(|c| ureq::AgentBuilder::new().tls_connector(Arc::new(c)).user_agent(USER_AGENT).timeout(std::time::Duration::from_secs(15)).build());
        // OSM tile usage policy: at most two connections
        for _ in 0..2 {
            let (jrx, dtx, ctx, dir, agent) = (jrx.clone(), dtx.clone(), ctx.clone(), dir.clone(), agent.clone());
            std::thread::spawn(move || loop {
                let Ok((z, x, y)) = jrx.lock().unwrap().recv() else { return };
                let file = dir.join(z.to_string()).join(x.to_string()).join(format!("{y}.png"));
                let bytes = std::fs::read(&file).ok().or_else(|| {
                    let mut buf = vec![];
                    let r = agent.as_ref()?.get(&format!("https://tile.openstreetmap.org/{z}/{x}/{y}.png")).call().ok()?;
                    std::io::Read::read_to_end(&mut r.into_reader(), &mut buf).ok()?;
                    let _ = std::fs::create_dir_all(file.parent()?);
                    let _ = std::fs::write(&file, &buf);
                    Some(buf)
                });
                let img = bytes.and_then(|b| image::load_from_memory(&b).ok()).map(|i| crate::imgs::to_color(&i.to_rgba8()));
                let _ = dtx.send(((z, x, y), img));
                ctx.request_repaint();
            });
        }
        Tiles { dir, jobs: jtx, done: drx, tex: HashMap::new(), pending: HashSet::new() }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((k, img)) = self.done.try_recv() {
            self.pending.remove(&k);
            self.tex.insert(k, img.map(|c| ctx.load_texture(format!("tile{k:?}"), c, egui::TextureOptions::LINEAR)));
        }
        if self.tex.len() > 400 { self.tex.clear(); }
    }

    fn get(&mut self, k: Key) -> Option<&TextureHandle> {
        if !self.tex.contains_key(&k) && self.pending.insert(k) { let _ = self.jobs.send(k); }
        self.tex.get(&k).and_then(|t| t.as_ref())
    }
}

pub fn show(ui: &mut egui::Ui, core: &mut Core, st: &mut MapState, list: &[usize]) {
    let pal = core.pal;
    let pts: Vec<(usize, (f64, f64))> = list.iter().filter_map(|i| core.photos[*i].gps.as_ref().map(|g| (*i, to_world(g.lat, g.lon)))).collect();
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    // fit all photos on the first frame and whenever the set changes
    if st.centre.is_none() || st.fitted_gen != core.gen {
        st.fitted_gen = core.gen;
        if !pts.is_empty() {
            let (x0, x1) = pts.iter().fold((1.0f64, 0.0f64), |a, p| (a.0.min(p.1 .0), a.1.max(p.1 .0)));
            let (y0, y1) = pts.iter().fold((1.0f64, 0.0f64), |a, p| (a.0.min(p.1 .1), a.1.max(p.1 .1)));
            st.centre = Some(((x0 + x1) / 2.0, (y0 + y1) / 2.0));
            let span = ((x1 - x0) * rect.width() as f64).max((y1 - y0) * rect.height() as f64).max(1e-9);
            st.zoom = ((rect.width().min(rect.height()) as f64 * 0.8 / span / TILE as f64).log2() as f32).clamp(1.5, 15.0);
        } else { st.centre = Some((0.5, 0.4)); st.zoom = 1.5; }
    }
    let (mut cx, mut cy) = st.centre.unwrap();
    let world = |zoom: f32| (TILE * 2f32.powf(zoom)) as f64;
    // pan, zoom around the cursor
    if resp.dragged() { let d = resp.drag_delta(); let w = world(st.zoom); cx -= d.x as f64 / w; cy -= d.y as f64 / w; }
    if resp.hovered() {
        let dy = ui.input(|i| i.smooth_scroll_delta.y);
        if dy != 0.0 {
            let nz = (st.zoom + dy * 0.004).clamp(1.0, MAX_ZOOM);
            if let Some(q) = resp.hover_pos() {
                let (w0, w1) = (world(st.zoom), world(nz));
                let off = q - rect.center();
                let (wx, wy) = (cx + off.x as f64 / w0, cy + off.y as f64 / w0);
                cx = wx - off.x as f64 / w1; cy = wy - off.y as f64 / w1;
            }
            st.zoom = nz;
        }
    }
    cy = cy.clamp(0.0, 1.0);
    st.centre = Some((cx, cy));
    let w = world(st.zoom);
    let to_scr = |(x, y): (f64, f64)| Pos2::new(rect.center().x + ((x - cx) * w) as f32, rect.center().y + ((y - cy) * w) as f32);

    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 12, pal.bg2);
    let tiles_on = core.s_bool("mapTiles", false);
    if tiles_on {
        let dir = core.lib.thumb_path("x").parent().and_then(|p| p.parent()).map(|p| p.join("tiles")).unwrap_or_default();
        let tiles = st.tiles.get_or_insert_with(|| Tiles::new(dir, ui.ctx().clone()));
        tiles.poll(ui.ctx());
        let z = (st.zoom.floor() as u32).min(MAX_ZOOM as u32);
        let s = 2f32.powf(st.zoom - z as f32);
        let n = 1u32 << z;
        let (wz, tile_px) = ((TILE * n as f32) as f64, TILE * s);
        let (left, top) = (cx * wz - (rect.width() / 2.0 / s) as f64, cy * wz - (rect.height() / 2.0 / s) as f64);
        let (tx0, ty0) = ((left / TILE as f64).floor().max(0.0) as u32, (top / TILE as f64).floor().max(0.0) as u32);
        let (tx1, ty1) = ((((left + (rect.width() / s) as f64) / TILE as f64).floor() as i64).min(n as i64 - 1).max(0) as u32, (((top + (rect.height() / s) as f64) / TILE as f64).floor() as i64).min(n as i64 - 1).max(0) as u32);
        for ty in ty0..=ty1 { for tx in tx0..=tx1 {
            let min = Pos2::new(rect.center().x + ((tx as f64 * TILE as f64 - cx * wz) as f32) * s, rect.center().y + ((ty as f64 * TILE as f64 - cy * wz) as f32) * s);
            let r = Rect::from_min_size(min, Vec2::splat(tile_px + 0.5));
            if let Some(t) = tiles.get((z, tx, ty)) { painter.image(t.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE); }
        } }
        painter.text(rect.right_bottom() - Vec2::new(8.0, 6.0), Align2::RIGHT_BOTTOM, "© OpenStreetMap contributors", FontId::proportional(11.0), Color32::from_black_alpha(200));
    } else {
        for k in (-180..=180).step_by(30) { let x = to_scr(to_world(0.0, k as f64)).x; painter.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], Stroke::new(1.0, pal.line)); }
        for k in (-80..=80).step_by(20) { let y = to_scr(to_world(k as f64, 0.0)).y; painter.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], Stroke::new(1.0, pal.line)); }
    }

    // photos, merged into clusters of nearby points
    let cell = 44.0f32;
    let mut clusters: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for (i, p) in &pts {
        let s = to_scr(*p);
        if rect.expand(30.0).contains(s) { clusters.entry(((s.x / cell).floor() as i32, (s.y / cell).floor() as i32)).or_default().push(*i); }
    }
    let ptr = resp.hover_pos();
    let mut hit: Option<Vec<usize>> = None;
    for members in clusters.values() {
        let sum = members.iter().filter_map(|i| core.photos[*i].gps.as_ref()).fold((0.0, 0.0), |a, g| { let w = to_world(g.lat, g.lon); (a.0 + w.0, a.1 + w.1) });
        let c = to_scr((sum.0 / members.len() as f64, sum.1 / members.len() as f64));
        let r = if members.len() == 1 { 7.0 } else { 13.0 + (members.len() as f32).log10() * 5.0 };
        let over = ptr.map(|q| q.distance(c) <= r + 2.0).unwrap_or(false);
        painter.circle(c, r, pal.accent.linear_multiply(if over { 1.0 } else { 0.85 }), Stroke::new(2.0, Color32::WHITE));
        if members.len() > 1 { painter.text(c, Align2::CENTER_CENTER, members.len().to_string(), FontId::proportional(12.0), pal.accent_ink); }
        if over { hit = Some(members.clone()); }
    }
    if let Some(m) = &hit {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if m.len() == 1 { egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), egui::Id::new("maptip"), egui::PopupAnchor::Pointer).show(|ui| { ui.label(&core.photos[m[0]].name); }); }
        if resp.clicked() {
            if m.len() == 1 || st.zoom >= MAX_ZOOM - 0.5 {
                let photos: Vec<_> = m.iter().map(|i| core.photos[*i].clone()).collect();
                core.cmds.push(Cmd::OpenViewer { list: photos, index: 0, edit: false, standalone: false, folder: String::new(), in_library: true });
            } else {
                let g: Vec<(f64, f64)> = m.iter().filter_map(|i| core.photos[*i].gps.as_ref().map(|g| to_world(g.lat, g.lon))).collect();
                st.centre = Some((g.iter().map(|p| p.0).sum::<f64>() / g.len() as f64, g.iter().map(|p| p.1).sum::<f64>() / g.len() as f64));
                st.zoom = (st.zoom + 2.0).min(MAX_ZOOM);
            }
        }
    }
    if pts.is_empty() { painter.text(rect.center(), Align2::CENTER_CENTER, tr("No photos with a location yet"), FontId::proportional(16.0), pal.text2); }

    if !tiles_on {
        // opt-in: loading tiles tells openstreetmap.org which area you look at
        let r = Rect::from_min_size(rect.left_top() + Vec2::new(14.0, 14.0), Vec2::new(420.0, 92.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
            egui::Frame::new().fill(pal.panel).stroke(Stroke::new(1.0, pal.line2)).corner_radius(12).inner_margin(12).show(ui, |ui| {
                ui.label(egui::RichText::new(tr("Show the street map? Map pieces are downloaded from openstreetmap.org, which sees the area you look at. Photos never leave your computer.")).size(12.5).color(pal.text2));
                if ui::primary(ui, Some("map"), &tr("Load map"), core).clicked() { core.set_setting("mapTiles", serde_json::json!(true)); }
            });
        });
    } else {
        let r = Rect::from_min_size(rect.right_top() + Vec2::new(-130.0, 10.0), Vec2::new(120.0, 30.0));
        if ui::plain(&mut ui.new_child(egui::UiBuilder::new().max_rect(r)), None, &tr("Turn map off"), core).clicked() { core.set_setting("mapTiles", serde_json::json!(false)); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mercator_corners() {
        let (x, y) = to_world(0.0, 0.0);
        assert!((x - 0.5).abs() < 1e-9 && (y - 0.5).abs() < 1e-9);
        let (x, y) = to_world(85.0511, -180.0);
        assert!(x.abs() < 1e-9 && y.abs() < 1e-3);
    }

    /// Network: downloads the world tile through the same TLS setup the map uses. Run with --ignored.
    #[test]
    #[ignore]
    fn fetches_a_tile() {
        let c = native_tls::TlsConnector::new().unwrap();
        let agent = ureq::AgentBuilder::new().tls_connector(Arc::new(c)).user_agent(USER_AGENT).build();
        let mut buf = vec![];
        std::io::Read::read_to_end(&mut agent.get("https://tile.openstreetmap.org/0/0/0.png").call().unwrap().into_reader(), &mut buf).unwrap();
        assert_eq!(image::load_from_memory(&buf).unwrap().width(), 256);
    }
}
