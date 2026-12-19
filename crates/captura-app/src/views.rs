//! Library views that are not the plain grid: filtering, Memories, Duplicates, Places.

use crate::core::Core;
use crate::i18n::{month_names, tr, trv};
use crate::library_ui::{Sort, View};
use crate::ui;
use captura_core::{pipeline::Edits, thumbs, Photo, PhotoPatch};
use chrono::{Datelike, TimeZone};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};

#[derive(Default)]
pub struct ViewsState {
    dups: Option<(u64, Vec<Vec<String>>)>,
    pan: Vec2,
    zoom: f32,
}

fn date_of(p: &Photo) -> chrono::DateTime<chrono::Local> {
    chrono::Local.timestamp_millis_opt(p.ts as i64).single().unwrap_or_else(chrono::Local::now)
}

/// Indexes into `core.photos` for the view, filtered by the search text and sorted.
pub fn visible(core: &Core, view: &View, search: &str, sort: Sort) -> Vec<usize> {
    let tokens: Vec<String> = search.split_whitespace().map(|t| t.to_lowercase()).collect();
    let mut out: Vec<usize> = core.photos.iter().enumerate().filter(|(_, p)| {
        let in_view = match view {
            View::Hidden => p.hidden,
            _ if p.hidden => false,
            View::Favorites => p.star,
            View::Screenshots => p.captured,
            View::Map => p.gps.is_some(),
            View::Album(id) => p.albums.contains(id),
            View::Folder(f) => p.folder == *f,
            View::Set(_, ids) => ids.contains(&p.id),
            _ => true,
        };
        in_view && tokens.iter().all(|t| matches_token(p, t, core))
    }).map(|(i, _)| i).collect();
    match sort {
        Sort::DateDesc => out.sort_by(|a, b| core.photos[*b].ts.partial_cmp(&core.photos[*a].ts).unwrap_or(std::cmp::Ordering::Equal)),
        Sort::DateAsc => out.sort_by(|a, b| core.photos[*a].ts.partial_cmp(&core.photos[*b].ts).unwrap_or(std::cmp::Ordering::Equal)),
        Sort::Name => out.sort_by(|a, b| captura_core::util::natural_cmp(&core.photos[*a].name, &core.photos[*b].name)),
        Sort::Size => out.sort_by(|a, b| core.photos[*b].size.cmp(&core.photos[*a].size)),
    }
    out
}

fn matches_token(p: &Photo, t: &str, core: &Core) -> bool {
    match t {
        "is:fav" | "is:star" => return p.star,
        "is:edited" => return p.edits.as_ref().map(|e| !Edits::from_value(e).is_identity()).unwrap_or(false),
        "has:gps" => return p.gps.is_some(),
        _ => {}
    }
    let d = date_of(p);
    let month = month_names()[d.month0() as usize].to_lowercase();
    let mut hay = format!("{} {} {} {} {} {} {}", p.name, p.folder, p.camera.clone().unwrap_or_default(), p.lens.clone().unwrap_or_default(), p.caption, d.year(), month);
    for tag in &p.tags { hay.push(' '); hay.push_str(tag); }
    for a in &p.albums { if let Some(al) = core.albums.iter().find(|x| x.id == *a) { hay.push(' '); hay.push_str(&al.name); } }
    hay.to_lowercase().contains(t)
}

fn cover(ui: &mut egui::Ui, core: &mut Core, rect: Rect, p: &Photo, radius: f32) {
    ui.painter().rect_filled(rect, radius, core.pal.tile);
    if let Some((id, size)) = core.imgs.thumb(p).map(|t| (t.id(), t.size_vec2())) {
        let (ta, ra) = (size.x / size.y, rect.width() / rect.height());
        let uv = if ta > ra { let k = ra / ta; Rect::from_min_max(Pos2::new(0.5 - k / 2.0, 0.0), Pos2::new(0.5 + k / 2.0, 1.0)) } else { let k = ta / ra; Rect::from_min_max(Pos2::new(0.0, 0.5 - k / 2.0), Pos2::new(1.0, 0.5 + k / 2.0)) };
        ui.painter().add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(id, uv));
    } else { core.thumbq.enqueue(&p.id, true); }
}

struct Card { title: String, sub: String, ids: Vec<String> }

/// "On this day" and best months, as cards. Returns the view to open.
pub fn memories(ui: &mut egui::Ui, core: &mut Core, _st: &mut ViewsState) -> Option<View> {
    let now = chrono::Local::now();
    let mut cards: Vec<Card> = vec![];
    let all: Vec<&Photo> = core.photos.iter().filter(|p| !p.hidden && p.dated).collect();
    let mut by_year: std::collections::BTreeMap<i32, Vec<String>> = Default::default();
    let mut by_month: std::collections::BTreeMap<(i32, u32), Vec<String>> = Default::default();
    for p in &all {
        let d = date_of(p);
        if d.year() < now.year() && d.month() == now.month() && (d.day() as i32 - now.day() as i32).abs() <= 3 { by_year.entry(d.year()).or_default().push(p.id.clone()); }
        by_month.entry((d.year(), d.month())).or_default().push(p.id.clone());
    }
    for (y, ids) in by_year.iter().rev() {
        let n = now.year() - y;
        cards.push(Card { title: trv(if n == 1 { "{n} year ago" } else { "{n} years ago" }, &[("n", n.to_string())]), sub: trv("{n} photos", &[("n", ids.len().to_string())]), ids: ids.clone() });
    }
    let mut months: Vec<_> = by_month.into_iter().filter(|(_, v)| v.len() >= 12).collect();
    months.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
    for ((y, m), ids) in months.into_iter().take(12) {
        cards.push(Card { title: format!("{} {}", month_names()[m as usize - 1], y), sub: trv("{n} photos", &[("n", ids.len().to_string())]), ids });
    }
    if cards.is_empty() {
        ui.vertical_centered(|ui| { ui.add_space(120.0); ui.label(egui::RichText::new(tr("No memories yet")).size(20.0).strong()); ui.label(tr("Memories appear once your library has photos with dates.")); });
        return None;
    }
    let mut open = None;
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.add_space(12.0);
        let w = ui.available_width();
        let per = ((w / 256.0) as usize).max(1);
        let cw = (w - 16.0 * (per as f32 - 1.0)) / per as f32;
        for chunk in cards.chunks(per) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                for c in chunk {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(cw, cw * 4.0 / 3.0), Sense::click());
                    let rect = if resp.hovered() { rect.translate(Vec2::new(0.0, -4.0)) } else { rect };
                    let mut pick = c.ids.clone();
                    pick.sort_by(|a, b| core.photo(b).map(|p| p.w).cmp(&core.photo(a).map(|p| p.w)));
                    if let Some(p) = pick.first().and_then(|i| core.photo(i)).cloned() { cover(ui, core, rect, &p, 18.0); }
                    let shade = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - 90.0), rect.max);
                    ui.painter().rect_filled(shade, egui::CornerRadius { nw: 0, ne: 0, sw: 18, se: 18 }, Color32::from_black_alpha(150));
                    ui.painter().text(Pos2::new(rect.left() + 18.0, rect.bottom() - 40.0), Align2::LEFT_BOTTOM, &c.title, FontId::proportional(20.0), Color32::WHITE);
                    ui.painter().text(Pos2::new(rect.left() + 18.0, rect.bottom() - 16.0), Align2::LEFT_BOTTOM, &c.sub, FontId::proportional(13.0), Color32::from_white_alpha(220));
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { open = Some(View::Set(c.title.clone(), c.ids.clone())); }
                }
            });
            ui.add_space(16.0);
        }
    });
    open
}

fn find_duplicates(core: &Core) -> Vec<Vec<String>> {
    let ps: Vec<&Photo> = core.photos.iter().filter(|p| !p.hidden && p.hash.is_some()).collect();
    let mut parent: Vec<usize> = (0..ps.len()).collect();
    fn root(p: &mut Vec<usize>, x: usize) -> usize { let mut r = x; while p[r] != r { r = p[r]; } let mut c = x; while p[c] != r { let n = p[c]; p[c] = r; c = n; } r }
    // exact bucket on hash first, then near matches on neighbours sorted by hash (cheap, misses some far pairs)
    let mut order: Vec<usize> = (0..ps.len()).collect();
    order.sort_by(|a, b| ps[*a].hash.cmp(&ps[*b].hash));
    for w in 0..order.len() {
        for k in 1..=8 {
            let Some(&j) = order.get(w + k) else { break };
            let i = order[w];
            if thumbs::hamming(ps[i].hash.as_deref().unwrap_or(""), ps[j].hash.as_deref().unwrap_or("")) <= 3 {
                let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                if a != b { parent[a] = b; }
            }
        }
    }
    let mut groups: std::collections::HashMap<usize, Vec<String>> = Default::default();
    for i in 0..ps.len() { let r = root(&mut parent, i); groups.entry(r).or_default().push(ps[i].id.clone()); }
    let mut out: Vec<Vec<String>> = groups.into_values().filter(|g| g.len() > 1).collect();
    out.sort_by(|a, b| b.len().cmp(&a.len()));
    out
}

pub fn duplicates(ui: &mut egui::Ui, core: &mut Core, st: &mut ViewsState) {
    if st.dups.as_ref().map(|d| d.0 != core.gen).unwrap_or(true) { st.dups = Some((core.gen, find_duplicates(core))); }
    let groups = st.dups.as_ref().unwrap().1.clone();
    if groups.is_empty() {
        ui.vertical_centered(|ui| { ui.add_space(120.0); ui.label(egui::RichText::new(tr("No duplicates found")).size(20.0).strong()); ui.label(tr("Similar photos are matched by their look, not their file name.")); });
        return;
    }
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.add_space(10.0);
        for g in &groups {
            let ps: Vec<Photo> = g.iter().filter_map(|i| core.photo(i).cloned()).collect();
            if ps.len() < 2 { continue; }
            egui::Frame::new().fill(core.pal.panel).stroke(Stroke::new(1.0, core.pal.line)).corner_radius(14).inner_margin(12).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(trv("{n} similar photos", &[("n", ps.len().to_string())])).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // keep the largest file, hide the rest (nothing is deleted)
                        if ui::plain(ui, Some("hidden"), &tr("Keep best, hide the rest"), core).clicked() {
                            let best = ps.iter().max_by_key(|p| (p.w as u64 * p.h as u64, p.size)).map(|p| p.id.clone()).unwrap_or_default();
                            let others: Vec<String> = ps.iter().filter(|p| p.id != best).map(|p| p.id.clone()).collect();
                            core.patch(&others, PhotoPatch { hidden: Some(true), ..Default::default() });
                            core.toast(trv("Hid {n} photos", &[("n", others.len().to_string())]));
                        }
                    });
                });
                ui.horizontal_wrapped(|ui| {
                    for p in &ps {
                        ui.vertical(|ui| {
                            let w = (150.0 * p.w.max(1) as f32 / p.h.max(1) as f32).clamp(80.0, 260.0);
                            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 150.0), Sense::click());
                            cover(ui, core, rect, p, 8.0);
                            if resp.clicked() { core.cmds.push(crate::core::Cmd::OpenViewer { list: ps.clone(), index: ps.iter().position(|q| q.id == p.id).unwrap_or(0), edit: false, standalone: false, folder: String::new(), in_library: true }); }
                            ui.label(egui::RichText::new(format!("{}×{} · {:.1} MB", p.w, p.h, p.size as f64 / 1048576.0)).size(11.5).color(core.pal.text3));
                            ui.label(egui::RichText::new(&p.name).size(11.5));
                        });
                    }
                });
            });
            ui.add_space(10.0);
        }
    });
}

/// Places: photos with GPS drawn as dots on a plain world grid.
/// shortcut: no map tiles (needs a tile provider and network); swap for `walkers` when the map is wanted.
pub fn map(ui: &mut egui::Ui, core: &mut Core, st: &mut ViewsState, list: &[usize]) {
    if st.zoom == 0.0 { st.zoom = 1.0; }
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let pal = core.pal;
    ui.painter().rect_filled(rect, 12, pal.bg2);
    if resp.dragged() { st.pan += resp.drag_delta(); }
    if resp.hovered() { let s = ui.input(|i| i.smooth_scroll_delta.y); if s != 0.0 { st.zoom = (st.zoom * (1.0 + s * 0.002)).clamp(1.0, 40.0); } }
    let base = rect.width().min(rect.height() * 2.0);
    let (w, h) = (base * st.zoom, base * st.zoom / 2.0);
    let origin = rect.center() + st.pan - Vec2::new(w / 2.0, h / 2.0);
    let to = |lat: f64, lon: f64| Pos2::new(origin.x + ((lon + 180.0) / 360.0) as f32 * w, origin.y + ((90.0 - lat) / 180.0) as f32 * h);
    let p = ui.painter().with_clip_rect(rect);
    for k in 0..=12 { let x = origin.x + w * k as f32 / 12.0; p.line_segment([Pos2::new(x, origin.y), Pos2::new(x, origin.y + h)], Stroke::new(1.0, pal.line)); }
    for k in 0..=6 { let y = origin.y + h * k as f32 / 6.0; p.line_segment([Pos2::new(origin.x, y), Pos2::new(origin.x + w, y)], Stroke::new(1.0, pal.line)); }
    let mut hit: Option<usize> = None;
    let ptr = resp.hover_pos();
    for i in list {
        let ph = &core.photos[*i];
        let Some(g) = &ph.gps else { continue };
        let pt = to(g.lat, g.lon);
        if !rect.contains(pt) { continue; }
        p.circle(pt, 5.0, pal.accent.linear_multiply(0.85), Stroke::new(1.5, Color32::WHITE));
        if ptr.map(|q| q.distance(pt) < 8.0).unwrap_or(false) { hit = Some(*i); }
    }
    if let Some(i) = hit {
        let ph = core.photos[i].clone();
        egui::show_tooltip_at_pointer(ui.ctx(), ui.layer_id(), egui::Id::new("maptip"), |ui| { ui.label(&ph.name); });
        if resp.clicked() { core.cmds.push(crate::core::Cmd::OpenViewer { list: list.iter().map(|i| core.photos[*i].clone()).collect(), index: list.iter().position(|x| *x == i).unwrap_or(0), edit: false, standalone: false, folder: String::new(), in_library: true }); }
    }
    p.text(rect.left_top() + Vec2::new(12.0, 10.0), Align2::LEFT_TOP, tr("Drag to pan, scroll to zoom. Map tiles are not available yet."), FontId::proportional(12.0), pal.text3);
}
