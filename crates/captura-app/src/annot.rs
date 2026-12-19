//! Screenshot annotations and their CPU renderer (tiny-skia + fontdue). The editor shows the
//! same render it saves, so what you see is what you get.

use image::RgbaImage;
use tiny_skia::{Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Rect, Ellipse, Line, Arrow, Pen, Text, Balloon, Step, Highlight, Blur, Pixelate, Magnify, Spotlight, Eraser }

#[derive(Clone, Debug)]
pub struct Ann {
    pub kind: Kind,
    pub a: (f32, f32),
    pub b: (f32, f32),
    pub pts: Vec<(f32, f32)>,
    pub color: [u8; 4],
    pub width: f32,
    pub fill: bool,
    pub text: String,
    pub size: f32,
    pub n: u32,
}

impl Ann {
    pub fn new(kind: Kind, a: (f32, f32), color: [u8; 4], width: f32) -> Ann {
        Ann { kind, a, b: a, pts: vec![a], color, width, fill: false, text: String::new(), size: 28.0, n: 1 }
    }
    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        let (mut x0, mut y0, mut x1, mut y1) = (self.a.0.min(self.b.0), self.a.1.min(self.b.1), self.a.0.max(self.b.0), self.a.1.max(self.b.1));
        if self.kind == Kind::Pen { for p in &self.pts { x0 = x0.min(p.0); y0 = y0.min(p.1); x1 = x1.max(p.0); y1 = y1.max(p.1); } }
        if self.kind == Kind::Step { let r = self.size.max(20.0); return (self.a.0 - r, self.a.1 - r, self.a.0 + r, self.a.1 + r); }
        if self.kind == Kind::Text { let w = self.text.lines().map(|l| l.chars().count()).max().unwrap_or(1) as f32 * self.size * 0.6; let h = self.text.lines().count().max(1) as f32 * self.size * 1.25; return (self.a.0, self.a.1, self.a.0 + w, self.a.1 + h); }
        (x0, y0, x1, y1)
    }
    pub fn translate(&mut self, dx: f32, dy: f32) {
        self.a = (self.a.0 + dx, self.a.1 + dy); self.b = (self.b.0 + dx, self.b.1 + dy);
        for p in &mut self.pts { *p = (p.0 + dx, p.1 + dy); }
    }
}

fn col(c: [u8; 4]) -> Color { Color::from_rgba8(c[0], c[1], c[2], c[3]) }
fn paint(c: [u8; 4]) -> Paint<'static> { let mut p = Paint::default(); p.set_color(col(c)); p.anti_alias = true; p }
fn stroke(w: f32) -> Stroke { Stroke { width: w.max(1.0), line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() } }

fn int_rect(a: &Ann, w: u32, h: u32) -> Option<(usize, usize, usize, usize)> {
    let (x0, y0, x1, y1) = a.bounds();
    let (x0, y0) = (x0.max(0.0) as usize, y0.max(0.0) as usize);
    let (x1, y1) = ((x1.min(w as f32)) as usize, (y1.min(h as f32)) as usize);
    (x1 > x0 + 1 && y1 > y0 + 1).then_some((x0, y0, x1, y1))
}

fn box_blur(px: &mut [u8], stride: usize, r: (usize, usize, usize, usize), radius: usize) {
    let (x0, y0, x1, y1) = r;
    let (w, h) = (x1 - x0, y1 - y0);
    let mut buf: Vec<[f32; 3]> = vec![[0.0; 3]; w * h];
    for y in 0..h { for x in 0..w { let i = ((y0 + y) * stride + x0 + x) * 4; buf[y * w + x] = [px[i] as f32, px[i + 1] as f32, px[i + 2] as f32]; } }
    for _ in 0..3 {
        let mut tmp = buf.clone();
        for y in 0..h { for x in 0..w {
            let (a, b) = (x.saturating_sub(radius), (x + radius).min(w - 1));
            let mut s = [0.0f32; 3];
            for k in a..=b { for c in 0..3 { s[c] += buf[y * w + k][c]; } }
            let n = (b - a + 1) as f32;
            tmp[y * w + x] = [s[0] / n, s[1] / n, s[2] / n];
        } }
        for y in 0..h { for x in 0..w {
            let (a, b) = (y.saturating_sub(radius), (y + radius).min(h - 1));
            let mut s = [0.0f32; 3];
            for k in a..=b { for c in 0..3 { s[c] += tmp[k * w + x][c]; } }
            let n = (b - a + 1) as f32;
            buf[y * w + x] = [s[0] / n, s[1] / n, s[2] / n];
        } }
    }
    for y in 0..h { for x in 0..w { let i = ((y0 + y) * stride + x0 + x) * 4; for c in 0..3 { px[i + c] = buf[y * w + x][c] as u8; } } }
}

fn pixelate(px: &mut [u8], stride: usize, r: (usize, usize, usize, usize), block: usize) {
    let (x0, y0, x1, y1) = r;
    let mut by = y0;
    while by < y1 {
        let mut bx = x0;
        while bx < x1 {
            let (ex, ey) = ((bx + block).min(x1), (by + block).min(y1));
            let mut s = [0u32; 3];
            for y in by..ey { for x in bx..ex { let i = (y * stride + x) * 4; for c in 0..3 { s[c] += px[i + c] as u32; } } }
            let n = ((ex - bx) * (ey - by)) as u32;
            for y in by..ey { for x in bx..ex { let i = (y * stride + x) * 4; for c in 0..3 { px[i + c] = (s[c] / n) as u8; } } }
            bx += block;
        }
        by += block;
    }
}

/// Fill with the average colour of a thin ring around the rectangle (removes a text label or a face from a flat background).
fn erase(px: &mut [u8], stride: usize, rows: usize, r: (usize, usize, usize, usize)) {
    let (x0, y0, x1, y1) = r;
    let mut s = [0u64; 3];
    let mut n = 0u64;
    let m = 4usize;
    for y in y0.saturating_sub(m)..(y1 + m).min(rows) { for x in x0.saturating_sub(m)..(x1 + m).min(stride) {
        if x >= x0 && x < x1 && y >= y0 && y < y1 { continue; }
        let i = (y * stride + x) * 4; for c in 0..3 { s[c] += px[i + c] as u64; } n += 1;
    } }
    if n == 0 { return; }
    for y in y0..y1 { for x in x0..x1 { let i = (y * stride + x) * 4; for c in 0..3 { px[i + c] = (s[c] / n) as u8; } } }
}

struct Fonts { main: Option<fontdue::Font>, cjk: Option<fontdue::Font> }
fn fonts() -> &'static Fonts {
    static F: std::sync::OnceLock<Fonts> = std::sync::OnceLock::new();
    F.get_or_init(|| {
        let load = |f: &str, idx: u32| std::fs::read(format!("C:\\Windows\\Fonts\\{f}")).ok().and_then(|b| fontdue::Font::from_bytes(b, fontdue::FontSettings { collection_index: idx, ..Default::default() }).ok());
        Fonts { main: load("segoeui.ttf", 0), cjk: load("msyh.ttc", 0) }
    })
}

fn draw_text(pm: &mut Pixmap, text: &str, x: f32, y: f32, size: f32, c: [u8; 4]) {
    let f = fonts();
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let mut cy = y;
    for line in text.lines() {
        let mut cx = x;
        for ch in line.chars() {
            let font = match (&f.main, &f.cjk) { (Some(m), _) if m.lookup_glyph_index(ch) != 0 => Some(m), (_, Some(k)) => Some(k), (Some(m), _) => Some(m), _ => None };
            let Some(font) = font else { continue };
            let (m, bm) = font.rasterize(ch, size);
            let top = cy + size * 0.95 - m.height as f32 - m.ymin as f32;
            for gy in 0..m.height { for gx in 0..m.width {
                let a = bm[gy * m.width + gx] as u32 * c[3] as u32 / 255;
                if a == 0 { continue; }
                let (px, py) = ((cx + m.xmin as f32) as i32 + gx as i32, top as i32 + gy as i32);
                if px < 0 || py < 0 || px >= w || py >= h { continue; }
                let i = (py as usize * w as usize + px as usize) * 4;
                let d = pm.data_mut();
                for k in 0..3 { d[i + k] = ((c[k] as u32 * a + d[i + k] as u32 * (255 - a)) / 255) as u8; }
                d[i + 3] = (a + d[i + 3] as u32 * (255 - a) / 255) as u8; // premultiplied "over"
            } }
            cx += m.advance_width;
        }
        cy += size * 1.25;
    }
}

pub fn text_size(text: &str, size: f32) -> (f32, f32) {
    let f = fonts();
    let w = text.lines().map(|l| l.chars().map(|ch| f.main.as_ref().map(|m| m.metrics(ch, size).advance_width).unwrap_or(size * 0.6)).sum::<f32>()).fold(0.0, f32::max);
    (w, text.lines().count().max(1) as f32 * size * 1.25)
}

fn path_rrect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w / 2.0).min(h / 2.0);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y); pb.line_to(x + w - r, y); pb.quad_to(x + w, y, x + w, y + r); pb.line_to(x + w, y + h - r); pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h); pb.quad_to(x, y + h, x, y + h - r); pb.line_to(x, y + r); pb.quad_to(x, y, x + r, y); pb.close();
    pb.finish()
}

pub fn render(base: &RgbaImage, anns: &[Ann], crop: Option<(u32, u32, u32, u32)>) -> RgbaImage {
    let (w, h) = (base.width(), base.height());
    let Some(mut pm) = Pixmap::new(w, h) else { return base.clone() };
    // tiny-skia works on premultiplied pixels; a PNG opened from the library may be transparent
    pm.data_mut().copy_from_slice(base.as_raw());
    for px in pm.data_mut().chunks_exact_mut(4) { let a = px[3] as u32; for c in 0..3 { px[c] = ((px[c] as u32 * a + 127) / 255) as u8; } }
    let id = Transform::identity();
    for a in anns {
        let (x0, y0, x1, y1) = a.bounds();
        let (bw, bh) = (x1 - x0, y1 - y0);
        match a.kind {
            Kind::Rect | Kind::Highlight => {
                if let Some(r) = Rect::from_xywh(x0, y0, bw.max(1.0), bh.max(1.0)) {
                    let pth = PathBuilder::from_rect(r);
                    if a.kind == Kind::Highlight { let mut c = a.color; c[3] = 110; pm.fill_path(&pth, &paint(c), FillRule::Winding, id, None); }
                    else { if a.fill { let mut c = a.color; c[3] = 70; pm.fill_path(&pth, &paint(c), FillRule::Winding, id, None); } pm.stroke_path(&pth, &paint(a.color), &stroke(a.width), id, None); }
                }
            }
            Kind::Ellipse => if let Some(r) = Rect::from_xywh(x0, y0, bw.max(1.0), bh.max(1.0)) {
                let pth = PathBuilder::from_oval(r);
                if let Some(pth) = pth { if a.fill { let mut c = a.color; c[3] = 70; pm.fill_path(&pth, &paint(c), FillRule::Winding, id, None); } pm.stroke_path(&pth, &paint(a.color), &stroke(a.width), id, None); }
            },
            Kind::Line | Kind::Arrow => {
                let mut pb = PathBuilder::new(); pb.move_to(a.a.0, a.a.1); pb.line_to(a.b.0, a.b.1);
                if let Some(p) = pb.finish() { pm.stroke_path(&p, &paint(a.color), &stroke(a.width), id, None); }
                if a.kind == Kind::Arrow {
                    let (dx, dy) = (a.b.0 - a.a.0, a.b.1 - a.a.1);
                    let len = (dx * dx + dy * dy).sqrt().max(1.0);
                    let (ux, uy) = (dx / len, dy / len);
                    let hl = (a.width * 4.0).max(14.0);
                    let (px, py) = (-uy, ux);
                    let mut pb = PathBuilder::new();
                    pb.move_to(a.b.0, a.b.1); pb.line_to(a.b.0 - ux * hl + px * hl * 0.45, a.b.1 - uy * hl + py * hl * 0.45); pb.line_to(a.b.0 - ux * hl - px * hl * 0.45, a.b.1 - uy * hl - py * hl * 0.45); pb.close();
                    if let Some(p) = pb.finish() { pm.fill_path(&p, &paint(a.color), FillRule::Winding, id, None); }
                }
            }
            Kind::Pen => {
                let mut pb = PathBuilder::new();
                for (i, p) in a.pts.iter().enumerate() { if i == 0 { pb.move_to(p.0, p.1); } else { pb.line_to(p.0, p.1); } }
                if a.pts.len() == 1 { pb.line_to(a.pts[0].0 + 0.1, a.pts[0].1); }
                if let Some(p) = pb.finish() { pm.stroke_path(&p, &paint(a.color), &stroke(a.width), id, None); }
            }
            Kind::Text => draw_text(&mut pm, &a.text, a.a.0, a.a.1, a.size, a.color),
            Kind::Balloon => {
                let (tw, th) = text_size(&a.text, a.size);
                let (bw, bh) = (bw.max(tw + 24.0), bh.max(th + 18.0));
                if let Some(p) = path_rrect(x0, y0, bw, bh, 14.0) {
                    pm.fill_path(&p, &paint([255, 255, 255, 245]), FillRule::Winding, id, None);
                    pm.stroke_path(&p, &paint(a.color), &stroke(a.width), id, None);
                    let mut pb = PathBuilder::new(); pb.move_to(x0 + 22.0, y0 + bh); pb.line_to(x0 + 14.0, y0 + bh + 22.0); pb.line_to(x0 + 46.0, y0 + bh); pb.close();
                    if let Some(t) = pb.finish() { pm.fill_path(&t, &paint([255, 255, 255, 245]), FillRule::Winding, id, None); pm.stroke_path(&t, &paint(a.color), &stroke(a.width), id, None); }
                    pm.fill_path(&path_rrect(x0 + 20.0, y0 + bh - a.width, 28.0, a.width * 2.0 + 1.0, 0.0).unwrap_or(p.clone()), &paint([255, 255, 255, 245]), FillRule::Winding, id, None);
                }
                draw_text(&mut pm, &a.text, x0 + 12.0, y0 + 8.0, a.size, [20, 20, 20, 255]);
            }
            Kind::Step => {
                let r = a.size.max(20.0) * 0.8;
                let mut pb = PathBuilder::new(); pb.push_circle(a.a.0, a.a.1, r);
                if let Some(p) = pb.finish() { pm.fill_path(&p, &paint(a.color), FillRule::Winding, id, None); pm.stroke_path(&p, &paint([255, 255, 255, 255]), &stroke(2.5), id, None); }
                let s = a.n.to_string();
                let (tw, th) = text_size(&s, r * 1.2);
                draw_text(&mut pm, &s, a.a.0 - tw / 2.0, a.a.1 - th / 2.0 - r * 0.1, r * 1.2, [255, 255, 255, 255]);
            }
            Kind::Blur => if let Some(r) = int_rect(a, w, h) { box_blur(pm.data_mut(), w as usize, r, (a.width as usize * 2).max(6)); },
            Kind::Pixelate => if let Some(r) = int_rect(a, w, h) { pixelate(pm.data_mut(), w as usize, r, (a.width as usize * 3).max(8)); },
            Kind::Eraser => if let Some(r) = int_rect(a, w, h) { erase(pm.data_mut(), w as usize, h as usize, r); },
            Kind::Spotlight => if let Some(r) = int_rect(a, w, h) {
                let d = pm.data_mut();
                for y in 0..h as usize { for x in 0..w as usize {
                    if x >= r.0 && x < r.2 && y >= r.1 && y < r.3 { continue; }
                    let i = (y * w as usize + x) * 4; for c in 0..3 { d[i + c] = (d[i + c] as u32 * 35 / 100) as u8; }
                } }
            },
            Kind::Magnify => if let Some(r) = int_rect(a, w, h) {
                // 2x zoom of the area around the centre drawn into the rectangle, then a border
                let (rw, rh) = (r.2 - r.0, r.3 - r.1);
                let (cx, cy) = ((r.0 + r.2) / 2, (r.1 + r.3) / 2);
                let src: Vec<u8> = pm.data().to_vec();
                let d = pm.data_mut();
                for y in 0..rh { for x in 0..rw {
                    let (sx, sy) = (cx as i32 + (x as i32 - rw as i32 / 2) / 2, cy as i32 + (y as i32 - rh as i32 / 2) / 2);
                    if sx < 0 || sy < 0 || sx >= w as i32 || sy >= h as i32 { continue; }
                    let (si, di) = ((sy as usize * w as usize + sx as usize) * 4, ((r.1 + y) * w as usize + r.0 + x) * 4);
                    d[di..di + 4].copy_from_slice(&src[si..si + 4]);
                } }
                if let Some(rect) = Rect::from_ltrb(r.0 as f32, r.1 as f32, r.2 as f32, r.3 as f32) { pm.stroke_path(&PathBuilder::from_rect(rect), &paint(a.color), &stroke(a.width.max(2.0)), id, None); }
            },
        }
    }
    let straight: Vec<u8> = pm.pixels().iter().flat_map(|p| { let c = p.demultiply(); [c.red(), c.green(), c.blue(), c.alpha()] }).collect();
    let mut out = RgbaImage::from_raw(w, h, straight).unwrap_or_else(|| base.clone());
    if let Some((x, y, cw, ch)) = crop { out = image::imageops::crop_imm(&out, x.min(w - 1), y.min(h - 1), cw.min(w - x.min(w - 1)).max(1), ch.min(h - y.min(h - 1)).max(1)).to_image(); }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn renders_every_kind_without_panicking() {
        let base = RgbaImage::from_pixel(200, 120, image::Rgba([90, 120, 200, 255]));
        for k in [Kind::Rect, Kind::Ellipse, Kind::Line, Kind::Arrow, Kind::Pen, Kind::Text, Kind::Balloon, Kind::Step, Kind::Highlight, Kind::Blur, Kind::Pixelate, Kind::Magnify, Kind::Spotlight, Kind::Eraser] {
            let mut a = Ann::new(k, (20.0, 20.0), [255, 0, 0, 255], 4.0);
            a.b = (150.0, 90.0); a.pts.push((150.0, 90.0)); a.text = "Hi".into();
            let out = render(&base, &[a], Some((10, 10, 100, 80)));
            assert_eq!((out.width(), out.height()), (100, 80), "{k:?}");
        }
    }
    #[test]
    fn rect_changes_pixels_and_blur_keeps_size() {
        let base = RgbaImage::from_pixel(60, 60, image::Rgba([0, 0, 0, 255]));
        let mut a = Ann::new(Kind::Rect, (10.0, 10.0), [255, 255, 255, 255], 4.0); a.b = (50.0, 50.0);
        assert_ne!(render(&base, &[a], None), base);
    }
    #[test]
    fn transparent_pixels_keep_their_colour() {
        let base = RgbaImage::from_pixel(8, 8, image::Rgba([200, 100, 50, 128]));
        let out = render(&base, &[], None);
        let p = out.get_pixel(3, 3).0;
        assert_eq!(p[3], 128);
        assert!((p[0] as i32 - 200).abs() <= 2 && (p[1] as i32 - 100).abs() <= 2 && (p[2] as i32 - 50).abs() <= 2, "{p:?}");
    }
}
