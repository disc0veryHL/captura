//! Non-destructive image pipeline, a port of public/pipeline.js: geometry (rotate, flip,
//! straighten, crop) then per-pixel tone, color, detail, filter, vignette and grain.
//! The edit description stays JSON-compatible with `library.json` (`user.edits`).

use image::{Rgba, RgbaImage};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::OnceLock;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Adj {
    pub exposure: f32, pub contrast: f32, pub highlights: f32, pub shadows: f32, pub whites: f32, pub blacks: f32, pub fill: f32,
    pub temp: f32, pub tint: f32, pub vibrance: f32, pub saturation: f32,
    pub clarity: f32, pub sharpen: f32, pub grain: f32, pub vignette: f32,
}

impl Adj {
    fn any(&self) -> bool {
        [self.exposure, self.contrast, self.highlights, self.shadows, self.whites, self.blacks, self.fill, self.temp, self.tint,
         self.vibrance, self.saturation, self.clarity, self.sharpen, self.grain, self.vignette].iter().any(|v| *v != 0.0)
    }
}

/// Crop rectangle in fractions (0..1) of the rotated frame.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Crop { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }

/// Per-channel input levels from "I'm feeling lucky".
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AutoLevels { pub lo: [f32; 3], pub hi: [f32; 3] }

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FilterSel { pub id: String, #[serde(default)] pub amount: Option<f32> }

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Edits {
    /// Quarter turns clockwise.
    pub rot: i32,
    pub flip: bool,
    /// Straighten, degrees.
    pub angle: f32,
    pub crop: Option<Crop>,
    pub auto: Option<AutoLevels>,
    pub adj: Adj,
    pub filter: Option<FilterSel>,
}

impl Edits {
    pub fn from_value(v: &Value) -> Edits { serde_json::from_value(v.clone()).unwrap_or_default() }
    pub fn to_value(&self) -> Value { serde_json::to_value(self).unwrap_or(Value::Null) }
    pub fn is_identity(&self) -> bool { self.rot.rem_euclid(4) == 0 && !self.flip && self.angle == 0.0 && self.crop.is_none() && !self.needs_pixels() }
    pub fn needs_pixels(&self) -> bool { self.auto.is_some() || self.filter.is_some() || self.adj.any() }
}

pub const FILTERS: &[(&str, &str)] = &[
    ("vivid", "Vivid"), ("warm", "Warmify"), ("cool", "Cool"), ("bw", "B&W"), ("noir", "Noir"), ("sepia", "Sepia"),
    ("cross", "Cross Process"), ("cinema", "Teal & Orange"), ("lomo", "Lomo"), ("faded", "1960s"), ("matte", "Matte"),
    ("duotone", "Duo-Tone"), ("infrared", "Infrared"), ("glow", "Glow"), ("heatmap", "Heat Map"), ("posterize", "Posterize"), ("invert", "Invert"),
];

// ---------------- geometry ----------------
/// Size of the frame after the quarter turns.
pub fn frame_size(sw: u32, sh: u32, e: &Edits) -> (u32, u32) { if e.rot.rem_euclid(2) == 1 { (sh, sw) } else { (sw, sh) } }

/// Zoom that keeps a straightened image covering the whole frame.
pub fn cover_scale(w: f32, h: f32, deg: f32) -> f32 {
    let a = deg.abs().to_radians();
    let (c, s) = (a.cos(), a.sin());
    ((w * c + h * s) / w).max((w * s + h * c) / h)
}

fn bilinear(img: &RgbaImage, x: f32, y: f32) -> [f32; 4] {
    let (w, h) = (img.width() as i32, img.height() as i32);
    let (fx, fy) = (x - 0.5, y - 0.5);
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - x0, fy - y0);
    let at = |xi: i32, yi: i32| img.get_pixel(xi.clamp(0, w - 1) as u32, yi.clamp(0, h - 1) as u32).0;
    let (p00, p10, p01, p11) = (at(x0 as i32, y0 as i32), at(x0 as i32 + 1, y0 as i32), at(x0 as i32, y0 as i32 + 1), at(x0 as i32 + 1, y0 as i32 + 1));
    let mut out = [0.0; 4];
    for c in 0..4 {
        let top = p00[c] as f32 * (1.0 - tx) + p10[c] as f32 * tx;
        let bot = p01[c] as f32 * (1.0 - tx) + p11[c] as f32 * tx;
        out[c] = top * (1.0 - ty) + bot * ty;
    }
    out
}

/// Rotate, flip, straighten and crop; the result's longest side is at most `max_size`.
/// One source pixel is one frame unit; each output pixel is mapped back into the source.
pub fn render_geometry(src: &RgbaImage, e: &Edits, max_size: u32, ignore_crop: bool) -> RgbaImage {
    let (w0, h0) = (src.width() as f32, src.height() as f32);
    let (fw, fh) = frame_size(src.width(), src.height(), e);
    let (fw, fh) = (fw as f32, fh as f32);
    let crop = if ignore_crop { None } else { e.crop }.unwrap_or(Crop { x: 0.0, y: 0.0, w: 1.0, h: 1.0 });
    let (cw, ch) = (crop.w * fw, crop.h * fh);
    let k = (max_size as f32 / cw.max(ch)).min(1.0);
    let (ow, oh) = (((cw * k).round() as u32).max(1), ((ch * k).round() as u32).max(1));
    let s = if e.angle != 0.0 { cover_scale(fw, fh, e.angle) } else { 1.0 };
    // pre-shrink big sources so the sampling below does not alias
    let shrink = k * s;
    let pre;
    let src = if shrink < 0.5 {
        let f = (shrink * 2.0).clamp(0.05, 1.0);
        pre = image::imageops::resize(src, ((w0 * f).round() as u32).max(1), ((h0 * f).round() as u32).max(1), image::imageops::FilterType::Triangle);
        &pre
    } else { src };
    let (sw, sh) = (src.width() as f32, src.height() as f32);
    let px_per_unit = sw / w0; // source pixels per frame unit after the optional pre-shrink
    let (ca, sa) = ((-e.angle.to_radians()).cos(), (-e.angle.to_radians()).sin());
    let rot = -(e.rot.rem_euclid(4) as f32) * std::f32::consts::FRAC_PI_2;
    let (cr, sr) = (rot.cos().round(), rot.sin().round()); // exact for quarter turns
    let mut out = RgbaImage::new(ow, oh);
    for (ox, oy, px) in out.enumerate_pixels_mut() {
        // output pixel → point in the frame, relative to the frame centre
        let (qx, qy) = ((ox as f32 + 0.5) / k + crop.x * fw - fw / 2.0, (oy as f32 + 0.5) / k + crop.y * fh - fh / 2.0);
        // undo straighten and zoom, then the quarter turns, then the flip
        let (ax, ay) = ((qx * ca - qy * sa) / s, (qx * sa + qy * ca) / s);
        let (bx, by) = (ax * cr - ay * sr, ax * sr + ay * cr);
        let bx = if e.flip { -bx } else { bx };
        let v = bilinear(src, bx * px_per_unit + sw / 2.0, by * px_per_unit + sh / 2.0);
        *px = Rgba([v[0].round() as u8, v[1].round() as u8, v[2].round() as u8, v[3].round() as u8]);
    }
    out
}

// ---------------- LUT helpers ----------------
fn srgb_to_lin() -> &'static [f32; 256] {
    static T: OnceLock<[f32; 256]> = OnceLock::new();
    T.get_or_init(|| std::array::from_fn(|i| { let c = i as f32 / 255.0; if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) } }))
}
fn lin_to_srgb_table() -> &'static [f32; 4097] {
    static T: OnceLock<[f32; 4097]> = OnceLock::new();
    T.get_or_init(|| std::array::from_fn(|i| { let c = i as f32 / 4096.0; if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 } }))
}
fn to_s(v: f32) -> f32 { lin_to_srgb_table()[if v <= 0.0 { 0 } else if v >= 1.0 { 4096 } else { (v * 4096.0) as usize }] }
fn clamp01(v: f32) -> f32 { v.clamp(0.0, 1.0) }
fn smooth(x: f32) -> f32 { x * x * (3.0 - 2.0 * x) }
fn lum(r: f32, g: f32, b: f32) -> f32 { 0.2126 * r + 0.7152 * g + 0.0722 * b }

fn curve(points: &[(f32, f32)]) -> [f32; 256] {
    std::array::from_fn(|i| {
        let i = i as f32;
        let mut j = 0;
        while j < points.len() - 2 && i > points[j + 1].0 { j += 1; }
        let ((x0, y0), (x1, y1)) = (points[j], points[j + 1]);
        let t = if x1 == x0 { 0.0 } else { clamp01((i - x0) / (x1 - x0)) };
        clamp01((y0 + (y1 - y0) * t) / 255.0)
    })
}
fn via(lut: &[f32; 256], v: f32) -> f32 { lut[if v <= 0.0 { 0 } else if v >= 1.0 { 255 } else { (v * 255.0 + 0.5) as usize }] }

struct Curves { cross: [[f32; 256]; 3], matte: [f32; 256], faded: [f32; 256], strong: [f32; 256] }
fn curves() -> &'static Curves {
    static T: OnceLock<Curves> = OnceLock::new();
    T.get_or_init(|| Curves {
        cross: [curve(&[(0., 0.), (60., 30.), (210., 255.), (255., 255.)]),
                curve(&[(0., 0.), (47., 38.), (101., 111.), (187., 206.), (255., 255.)]),
                curve(&[(0., 32.), (255., 216.)])],
        matte: curve(&[(0., 32.), (64., 72.), (190., 200.), (255., 236.)]),
        faded: curve(&[(0., 40.), (128., 132.), (255., 228.)]),
        strong: curve(&[(0., 0.), (60., 30.), (128., 128.), (196., 226.), (255., 255.)]),
    })
}
const HEAT: [[f32; 3]; 6] = [[0., 0., 0.5], [0., 0.6, 1.], [0.1, 0.9, 0.3], [1., 0.95, 0.1], [1., 0.35, 0.], [0.9, 0., 0.]];

fn tone_lut(a: &Adj) -> Vec<f32> {
    let (b0, w1) = (-0.12 * a.blacks, 1.0 - 0.12 * a.whites);
    (0..1024).map(|i| {
        let mut x = clamp01((i as f32 / 1023.0 - b0) / (w1 - b0));
        if a.fill != 0.0 { x = x.powf(1.0 / (1.0 + 0.9 * a.fill)); }
        if a.shadows != 0.0 { x += a.shadows * 1.1 * x * (1.0 - x) * (1.0 - x); }
        if a.highlights != 0.0 { x += a.highlights * 1.1 * x * x * (1.0 - x); }
        x = clamp01(x);
        if a.contrast > 0.0 { x += a.contrast * (smooth(x) - x) * 1.4; } else if a.contrast < 0.0 { x = 0.5 + (x - 0.5) * (1.0 + a.contrast * 0.6); }
        clamp01(x)
    }).collect()
}

// ---------------- blur ----------------
fn box_pass(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize, horizontal: bool) {
    let (n, lines) = if horizontal { (w, h) } else { (h, w) };
    let (step, line_step) = if horizontal { (1, w) } else { (w, 1) };
    let inv = 1.0 / (2 * r + 1) as f32;
    for l in 0..lines {
        let base = l * line_step;
        let mut acc = src[base] * (r + 1) as f32;
        for i in 1..=r { acc += src[base + i.min(n - 1) * step]; }
        for i in 0..n {
            dst[base + i * step] = acc * inv;
            let (add, sub) = ((i + r + 1).min(n - 1), i.saturating_sub(r));
            acc += src[base + add * step] - src[base + sub * step];
        }
    }
}
fn blur(src: &[f32], w: usize, h: usize, r: f32) -> Vec<f32> {
    let r = r.round().max(1.0) as usize;
    let (mut a, mut b) = (src.to_vec(), vec![0.0; src.len()]);
    for _ in 0..3 { box_pass(&a, &mut b, w, h, r, true); box_pass(&b, &mut a, w, h, r, false); }
    a
}

// ---------------- filters ----------------
#[derive(Clone, Copy, PartialEq)]
enum F { Vivid, Warm, Cool, Bw, Noir, Sepia, Cross, Cinema, Lomo, Faded, Matte, Duotone, Infrared, Glow, Heatmap, Posterize, Invert }

fn filter_of(id: &str) -> Option<F> {
    Some(match id {
        "vivid" => F::Vivid, "warm" => F::Warm, "cool" => F::Cool, "bw" => F::Bw, "noir" => F::Noir, "sepia" => F::Sepia, "cross" => F::Cross,
        "cinema" => F::Cinema, "lomo" => F::Lomo, "faded" => F::Faded, "matte" => F::Matte, "duotone" => F::Duotone, "infrared" => F::Infrared,
        "glow" => F::Glow, "heatmap" => F::Heatmap, "posterize" => F::Posterize, "invert" => F::Invert, _ => return None,
    })
}

fn apply_filter(f: F, (mut r, mut g, mut b): (f32, f32, f32), x: f32, y: f32, blur_l: f32) -> (f32, f32, f32) {
    let c = curves();
    match f {
        F::Vivid => {
            let l = lum(r, g, b);
            let k = 1.4;
            (r, g, b) = (l + (r - l) * k, l + (g - l) * k, l + (b - l) * k);
            r = smooth(clamp01(r)) * 0.4 + r * 0.6; g = smooth(clamp01(g)) * 0.4 + g * 0.6; b = smooth(clamp01(b)) * 0.4 + b * 0.6;
        }
        F::Warm => { r = r * 1.08 + 0.02; g *= 1.02; b *= 0.86; }
        F::Cool => { r *= 0.9; g *= 0.99; b = b * 1.08 + 0.03; }
        F::Bw => { let m = 0.3 * r + 0.59 * g + 0.11 * b; let l = smooth(clamp01(m)) * 0.3 + m * 0.7; (r, g, b) = (l, l, l); }
        F::Noir => { let l = via(&c.strong, via(&c.strong, lum(r, g, b))); (r, g, b) = (l, l, l); }
        F::Sepia => {
            let (nr, ng, nb) = (0.393 * r + 0.769 * g + 0.189 * b, 0.349 * r + 0.686 * g + 0.168 * b, 0.272 * r + 0.534 * g + 0.131 * b);
            (r, g, b) = (nr * 0.9, ng * 0.9, nb * 0.9);
        }
        F::Cross => { r = via(&c.cross[0], r); g = via(&c.cross[1], g); b = via(&c.cross[2], b) * 0.8; }
        F::Cinema => {
            let t = (lum(r, g, b) - 0.5) * 0.35;
            r += t * 0.9; g += t * 0.15; b -= t * 0.9;
            r = r * 0.95 + 0.02; b = b * 0.95 + 0.03;
        }
        F::Lomo => {
            let l = lum(r, g, b);
            let k = 1.35;
            r = via(&c.strong, l + (r - l) * k); g = via(&c.strong, l + (g - l) * k); b = via(&c.strong, l + (b - l) * k) * 0.95;
            let (dx, dy) = (x - 0.5, y - 0.5);
            let v = 1.0 - ((dx * dx + dy * dy) * 2.2).min(1.0) * 0.75;
            r *= v; g *= v; b *= v;
        }
        F::Faded => {
            let l = lum(r, g, b);
            r = via(&c.faded, l + (r - l) * 0.65) * 1.04; g = via(&c.faded, l + (g - l) * 0.65); b = via(&c.faded, l + (b - l) * 0.65) * 0.9;
        }
        F::Matte => { r = via(&c.matte, r); g = via(&c.matte, g); b = via(&c.matte, b); }
        F::Duotone => { let l = clamp01(lum(r, g, b)); r = 0.10 + l * 0.90; g = 0.12 + l * 0.72; b = 0.32 + l * 0.24; }
        F::Infrared => { let l = clamp01(-0.25 * r + 1.45 * g - 0.2 * b); let l = smooth(l) * 0.5 + l * 0.5; (r, g, b) = (l, l, l); }
        F::Glow => { r = 1.0 - (1.0 - r) * (1.0 - blur_l * 0.55); g = 1.0 - (1.0 - g) * (1.0 - blur_l * 0.55); b = 1.0 - (1.0 - b) * (1.0 - blur_l * 0.55); }
        F::Heatmap => {
            let l = clamp01(lum(r, g, b)) * (HEAT.len() - 1) as f32;
            let i = (l as usize).min(HEAT.len() - 2);
            let t = l - i as f32;
            let (a, d) = (HEAT[i], HEAT[i + 1]);
            (r, g, b) = (a[0] + (d[0] - a[0]) * t, a[1] + (d[1] - a[1]) * t, a[2] + (d[2] - a[2]) * t);
        }
        F::Posterize => { let n = 4.0; r = (clamp01(r) * n).round() / n; g = (clamp01(g) * n).round() / n; b = (clamp01(b) * n).round() / n; }
        F::Invert => { r = 1.0 - r; g = 1.0 - g; b = 1.0 - b; }
    }
    (r, g, b)
}

// ---------------- auto ("I'm feeling lucky") ----------------
pub fn compute_auto(img: &RgbaImage) -> AutoLevels {
    let mut hist = [[0u32; 256]; 3];
    let mut n = 0u32;
    for p in img.as_raw().chunks_exact(4).step_by(2) { hist[0][p[0] as usize] += 1; hist[1][p[1] as usize] += 1; hist[2][p[2] as usize] += 1; n += 1; }
    let pct = |h: &[u32; 256], p: f32| { let t = n as f32 * p; let mut acc = 0.0; for (i, c) in h.iter().enumerate() { acc += *c as f32; if acc >= t { return i as f32; } } 255.0 };
    let (mut lo, mut hi) = ([0f32; 3], [0f32; 3]);
    for c in 0..3 {
        let (mut l, mut h) = (pct(&hist[c], 0.005), pct(&hist[c], 0.995));
        if h - l < 80.0 { let m = (h + l) / 2.0; l = (m - 40.0).max(0.0); h = (m + 40.0).min(255.0); }
        lo[c] = l.min(60.0) / 255.0;
        hi[c] = h.max(190.0) / 255.0;
    }
    // keep neutral balance gentle: blend channel levels toward their mean
    let (mlo, mhi) = ((lo[0] + lo[1] + lo[2]) / 3.0, (hi[0] + hi[1] + hi[2]) / 3.0);
    AutoLevels { lo: lo.map(|v| v * 0.6 + mlo * 0.4), hi: hi.map(|v| v * 0.6 + mhi * 0.4) }
}

// ---------------- main per-pixel pass ----------------
pub fn process_pixels(img: &mut RgbaImage, e: &Edits) {
    if !e.needs_pixels() { return; }
    let a = &e.adj;
    let (w, h) = (img.width() as usize, img.height() as usize);
    let scale = w.max(h) as f32 / 1500.0;

    // per-channel input LUT: auto levels + sRGB→linear + exposure + white balance
    let expo = 2f32.powf(a.exposure * 1.5);
    let wb = [1.0 + 0.22 * a.temp - 0.04 * a.tint, 1.0 - 0.18 * a.tint, 1.0 - 0.22 * a.temp - 0.04 * a.tint];
    let lin = srgb_to_lin();
    let in_lut: Vec<[f32; 256]> = (0..3).map(|c| std::array::from_fn(|i| {
        let mut v = i as f32 / 255.0;
        if let Some(au) = &e.auto { v = clamp01((v - au.lo[c]) / (au.hi[c] - au.lo[c]).max(0.05)); }
        to_s(lin[(v * 255.0).round() as usize] * expo * wb[c])
    })).collect();
    let tone = tone_lut(a);
    let t = |v: f32| tone[if v <= 0.0 { 0 } else if v >= 1.0 { 1023 } else { (v * 1023.0 + 0.5) as usize }];

    let filt = e.filter.as_ref().and_then(|f| filter_of(&f.id).map(|id| (id, f.amount.unwrap_or(1.0))));
    let need_big = a.clarity != 0.0 || filt.map(|f| f.0 == F::Glow).unwrap_or(false);
    let (mut lt, mut blur_big, mut blur_small) = (None, None, None);
    if need_big || a.sharpen != 0.0 {
        let l: Vec<f32> = img.as_raw().chunks_exact(4).map(|p| lum(t(in_lut[0][p[0] as usize]), t(in_lut[1][p[1] as usize]), t(in_lut[2][p[2] as usize]))).collect();
        if need_big { blur_big = Some(blur(&l, w, h, (w.max(h) as f32 / 60.0).max(2.0))); }
        if a.sharpen != 0.0 { blur_small = Some(blur(&l, w, h, (scale * 1.2).max(1.0))); }
        lt = Some(l);
    }

    let (sat, vib) = (1.0 + a.saturation, a.vibrance);
    let (vig, grain, gscale) = (a.vignette, a.grain * 0.22, scale.max(1.0));
    img.as_mut().par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        let ny = y as f32 / (h as f32 - 1.0).max(1.0);
        for x in 0..w {
            let i = y * w + x;
            let p = &mut row[x * 4..x * 4 + 4];
            let mut r = t(in_lut[0][p[0] as usize]);
            let mut g = t(in_lut[1][p[1] as usize]);
            let mut b = t(in_lut[2][p[2] as usize]);
            if let Some(lt) = &lt {
                let mut delta = 0.0;
                if a.clarity != 0.0 { let l = lt[i]; delta += (l - blur_big.as_ref().unwrap()[i]) * a.clarity * 1.6 * (1.0 - (2.0 * l - 1.0) * (2.0 * l - 1.0)); }
                if a.sharpen != 0.0 { delta += (lt[i] - blur_small.as_ref().unwrap()[i]) * a.sharpen * 2.5; }
                r += delta; g += delta; b += delta;
            }
            if sat != 1.0 || vib != 0.0 {
                let l = lum(r, g, b);
                let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
                let f = sat * (1.0 + vib * (1.0 - clamp01((mx - mn) * 1.5)));
                r = l + (r - l) * f; g = l + (g - l) * f; b = l + (b - l) * f;
            }
            let nx = x as f32 / (w as f32 - 1.0).max(1.0);
            if let Some((id, amt)) = filt {
                let bl = blur_big.as_ref().map(|v| v[i]).unwrap_or(0.0);
                let (fr, fg, fb) = apply_filter(id, (r, g, b), nx, ny, bl);
                r += (fr - r) * amt; g += (fg - g) * amt; b += (fb - b) * amt;
            }
            if vig != 0.0 {
                let (dx, dy) = (nx - 0.5, ny - 0.5);
                let dd = ((dx * dx + dy * dy) * 2.0).min(1.0);
                let k = vig.abs() * dd.powf(1.4) * 0.9;
                if vig > 0.0 { r *= 1.0 - k; g *= 1.0 - k; b *= 1.0 - k; } else { r += (1.0 - r) * k; g += (1.0 - g) * k; b += (1.0 - b) * k; }
            }
            if grain != 0.0 {
                let mut s = ((x as f32 / gscale).floor() as i64 * 374761393 + (y as f32 / gscale).floor() as i64 * 668265263) as i32 as u32;
                s = (s ^ (s >> 13)).wrapping_mul(1274126177);
                s ^= s >> 16;
                let nz = ((s & 0xffff) as f32 / 65535.0 - 0.5) * grain;
                r += nz; g += nz; b += nz;
            }
            p[0] = (r * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            p[1] = (g * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            p[2] = (b * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
    });
}

/// Everything the GPU preview shader needs; mirrors `process_pixels` (same LUTs, same maths).
pub struct GpuParams { pub luts: Vec<f32>, pub sat: f32, pub vib: f32, pub vig: f32, pub grain: f32, pub gscale: f32, pub filter: u32, pub amount: f32 }

/// Layout of `GpuParams::luts`: input LUT 3x256, tone LUT 1024, then the curves cross0..2, matte, faded, strong (256 each).
pub const GPU_LUT_LEN: usize = 768 + 1024 + 6 * 256;

/// `None` when the edits need a blur (clarity, sharpen, glow): those stay on the CPU path.
pub fn gpu_params(e: &Edits, w: u32, h: u32) -> Option<GpuParams> {
    let a = &e.adj;
    let filt = e.filter.as_ref().and_then(|f| filter_of(&f.id).map(|id| (id, f.amount.unwrap_or(1.0))));
    if a.clarity != 0.0 || a.sharpen != 0.0 || filt.map(|f| f.0 == F::Glow).unwrap_or(false) { return None; }
    let expo = 2f32.powf(a.exposure * 1.5);
    let wb = [1.0 + 0.22 * a.temp - 0.04 * a.tint, 1.0 - 0.18 * a.tint, 1.0 - 0.22 * a.temp - 0.04 * a.tint];
    let lin = srgb_to_lin();
    let mut luts = Vec::with_capacity(GPU_LUT_LEN);
    for c in 0..3 {
        for i in 0..256 {
            let mut v = i as f32 / 255.0;
            if let Some(au) = &e.auto { v = clamp01((v - au.lo[c]) / (au.hi[c] - au.lo[c]).max(0.05)); }
            luts.push(to_s(lin[(v * 255.0).round() as usize] * expo * wb[c]));
        }
    }
    luts.extend(tone_lut(a));
    let cv = curves();
    for k in 0..3 { luts.extend_from_slice(&cv.cross[k]); }
    luts.extend_from_slice(&cv.matte); luts.extend_from_slice(&cv.faded); luts.extend_from_slice(&cv.strong);
    let filter = filt.and_then(|(id, _)| FILTERS.iter().position(|f| filter_of(f.0) == Some(id))).map(|i| i as u32 + 1).unwrap_or(0);
    Some(GpuParams { luts, sat: 1.0 + a.saturation, vib: a.vibrance, vig: a.vignette, grain: a.grain * 0.22, gscale: (w.max(h) as f32 / 1500.0).max(1.0), filter, amount: filt.map(|f| f.1).unwrap_or(1.0) })
}

/// Render a source with edits to an image no larger than `max_size` (use `u32::MAX` for full size).
pub fn render_edited(src: &RgbaImage, e: &Edits, max_size: u32, ignore_crop: bool) -> RgbaImage {
    let mut out = render_geometry(src, e, max_size, ignore_crop);
    process_pixels(&mut out, e);
    out
}

/// Edit renderer for thumbnails: output is already sized for a `thumb_h`-tall thumbnail.
pub fn render_thumb(src: RgbaImage, v: &Value, thumb_h: u32, max_w: u32) -> RgbaImage {
    let e = Edits::from_value(v);
    let (fw, fh) = frame_size(src.width(), src.height(), &e);
    let c = e.crop.unwrap_or(Crop { x: 0.0, y: 0.0, w: 1.0, h: 1.0 });
    let ar = (c.w * fw as f32) / (c.h * fh as f32).max(1.0);
    let max = if ar >= 1.0 { ((thumb_h as f32 * ar).round() as u32).min(max_w) } else { thumb_h };
    render_edited(&src, &e, max, false)
}

/// 64-bin per-channel histogram from a sample of the pixels.
pub fn histogram(img: &RgbaImage) -> [[u32; 64]; 3] {
    let mut h = [[0u32; 64]; 3];
    let step = ((img.as_raw().len() / 4 / 120_000).max(1)) as usize;
    for p in img.as_raw().chunks_exact(4).step_by(step) { h[0][(p[0] >> 2) as usize] += 1; h[1][(p[1] >> 2) as usize] += 1; h[2][(p[2] >> 2) as usize] += 1; }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn gpu_params_layout_and_blur_fallback() {
        let mut e = Edits::default();
        assert_eq!(gpu_params(&e, 800, 600).unwrap().luts.len(), GPU_LUT_LEN);
        e.adj.clarity = 0.3;
        assert!(gpu_params(&e, 800, 600).is_none());
        e.adj.clarity = 0.0;
        e.filter = Some(FilterSel { id: "invert".into(), amount: None });
        assert_eq!(gpu_params(&e, 800, 600).unwrap().filter, 17);
    }

    fn gradient(w: u32, h: u32) -> RgbaImage { RgbaImage::from_fn(w, h, |x, y| Rgba([(x * 255 / w) as u8, (y * 255 / h) as u8, 90, 255])) }

    #[test]
    fn identity_edits_keep_pixels() {
        let img = gradient(40, 30);
        let e = Edits::default();
        assert!(e.is_identity());
        assert_eq!(render_edited(&img, &e, u32::MAX, false), img);
    }

    #[test]
    fn rotate_and_flip_move_corners() {
        let mut img = RgbaImage::new(4, 2);
        img.put_pixel(0, 0, Rgba([255, 0, 0, 255])); // top-left red
        let cw = render_geometry(&img, &Edits { rot: 1, ..Default::default() }, u32::MAX, false);
        assert_eq!(cw.dimensions(), (2, 4));
        assert_eq!(cw.get_pixel(1, 0).0, [255, 0, 0, 255]); // clockwise: top-left → top-right
        let fl = render_geometry(&img, &Edits { flip: true, ..Default::default() }, u32::MAX, false);
        assert_eq!(fl.get_pixel(3, 0).0, [255, 0, 0, 255]);
        let r4 = render_geometry(&img, &Edits { rot: 4, ..Default::default() }, u32::MAX, false);
        assert_eq!(r4, img);
    }

    #[test]
    fn crop_and_max_size() {
        let img = gradient(100, 50);
        let e = Edits { crop: Some(Crop { x: 0.5, y: 0.0, w: 0.5, h: 1.0 }), ..Default::default() };
        assert_eq!(render_geometry(&img, &e, u32::MAX, false).dimensions(), (50, 50));
        assert_eq!(render_geometry(&img, &e, u32::MAX, true).dimensions(), (100, 50));
        assert_eq!(render_geometry(&img, &Edits::default(), 25, false).dimensions(), (25, 13));
    }

    #[test]
    fn straighten_zooms_to_cover() {
        let img = RgbaImage::from_pixel(60, 40, Rgba([200, 100, 50, 255]));
        let out = render_geometry(&img, &Edits { angle: 5.0, ..Default::default() }, u32::MAX, false);
        assert!(out.pixels().all(|p| p.0 == [200, 100, 50, 255]), "no uncovered corners");
    }

    #[test]
    fn tone_and_filters() {
        let img = gradient(32, 32);
        let mut up = img.clone();
        process_pixels(&mut up, &Edits { adj: Adj { exposure: 0.5, ..Default::default() }, ..Default::default() });
        assert!(up.get_pixel(16, 16).0[0] > img.get_pixel(16, 16).0[0]);
        let mut inv = img.clone();
        process_pixels(&mut inv, &Edits { filter: Some(FilterSel { id: "invert".into(), amount: None }), ..Default::default() });
        let (a, b) = (img.get_pixel(5, 5).0, inv.get_pixel(5, 5).0);
        assert!((a[0] as i32 + b[0] as i32 - 255).abs() <= 2 && b[3] == 255);
        for (id, _) in FILTERS {
            let mut x = img.clone();
            process_pixels(&mut x, &Edits { filter: Some(FilterSel { id: id.to_string(), amount: Some(1.0) }), adj: Adj { clarity: 0.3, sharpen: 0.3, grain: 0.2, vignette: 0.3, ..Default::default() }, ..Default::default() });
            assert_eq!(x.dimensions(), (32, 32), "{id}");
        }
    }

    #[test]
    fn json_roundtrip_matches_library_format() {
        let v = json!({ "rot": 1, "flip": true, "angle": 2.5, "crop": { "x": 0.1, "y": 0.1, "w": 0.5, "h": 0.5 }, "auto": null,
            "adj": { "exposure": 0.2 }, "filter": { "id": "bw", "amount": 0.7 }, "unknownFuture": 1 });
        let e = Edits::from_value(&v);
        assert_eq!((e.rot, e.flip, e.adj.exposure), (1, true, 0.2));
        assert_eq!(e.filter.as_ref().unwrap().id, "bw");
        assert!(Edits::from_value(&json!(null)).is_identity());
        assert!(!e.is_identity());
    }

    #[test]
    fn auto_levels_stretch() {
        let img = RgbaImage::from_fn(50, 50, |x, _| Rgba([(100 + x) as u8, (100 + x) as u8, (100 + x) as u8, 255]));
        let a = compute_auto(&img);
        assert!(a.lo[0] > 0.2 && a.hi[0] < 1.0 && a.lo[0] < a.hi[0]);
    }
}
