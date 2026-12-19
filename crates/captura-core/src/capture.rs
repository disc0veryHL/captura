//! Screen capture with xcap: monitors, visible windows (for snapping), crops.
//! Coordinates from xcap are physical pixels in virtual-screen space.

use image::RgbaImage;
use xcap::{Monitor, Window};

pub struct Grab {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    pub image: RgbaImage,
}

impl Grab {
    /// Grab pixels per logical (DIP) pixel.
    pub fn pixel_ratio(&self) -> f64 { self.image.width() as f64 / (self.width as f64 / self.scale) }
}

pub fn grab_all() -> Vec<Grab> {
    let mut out = vec![];
    for m in Monitor::all().unwrap_or_default() {
        let (Ok(x), Ok(y), Ok(w), Ok(h)) = (m.x(), m.y(), m.width(), m.height()) else { continue };
        let scale = m.scale_factor().unwrap_or(1.0) as f64;
        if let Ok(image) = m.capture_image() {
            out.push(Grab { x, y, width: w, height: h, scale, image });
        }
    }
    out
}

pub fn grab_at(px: i32, py: i32) -> Option<Grab> {
    let m = Monitor::from_point(px, py).ok().or_else(|| Monitor::all().ok()?.into_iter().next())?;
    let (x, y, w, h) = (m.x().ok()?, m.y().ok()?, m.width().ok()?, m.height().ok()?);
    let scale = m.scale_factor().unwrap_or(1.0) as f64;
    Some(Grab { x, y, width: w, height: h, scale, image: m.capture_image().ok()? })
}

/// A display: physical position and size, and its DPI scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorRect { pub x: i32, pub y: i32, pub width: u32, pub height: u32, pub scale: f64 }

pub fn monitor_at(px: i32, py: i32) -> Option<MonitorRect> {
    let m = Monitor::from_point(px, py).ok().or_else(|| Monitor::all().ok()?.into_iter().next())?;
    Some(MonitorRect { x: m.x().ok()?, y: m.y().ok()?, width: m.width().ok()?, height: m.height().ok()?, scale: m.scale_factor().unwrap_or(1.0) as f64 })
}

pub struct WinRect { pub x: i32, pub y: i32, pub w: u32, pub h: u32, pub title: String, pub focused: bool }

/// Window rectangle in a monitor's logical pixels (what the region overlay snaps to).
#[derive(Debug, Clone, PartialEq)]
pub struct RelWin { pub x: f64, pub y: f64, pub width: f64, pub height: f64, pub title: String }

/// Titles of Captura's own overlay/pin windows; the native UI must use exactly these.
pub const OWN_WINDOW_TITLES: [&str; 2] = ["Captura capture", "Captura pin"];

/// Visible top-level windows, top-most first, excluding Captura's own overlays.
pub fn windows() -> Vec<WinRect> {
    let mut list: Vec<(i32, WinRect)> = Window::all().unwrap_or_default().into_iter().filter_map(|w| {
        if w.is_minimized().unwrap_or(true) { return None; }
        let (x, y, ww, hh) = (w.x().ok()?, w.y().ok()?, w.width().ok()?, w.height().ok()?);
        if ww < 30 || hh < 30 { return None; }
        let title = w.title().unwrap_or_default();
        if OWN_WINDOW_TITLES.contains(&title.as_str()) { return None; }
        let z = w.z().unwrap_or(0);
        Some((z, WinRect { x, y, w: ww, h: hh, title, focused: w.is_focused().unwrap_or(false) }))
    }).collect();
    list.sort_by(|a, b| b.0.cmp(&a.0));
    list.into_iter().map(|x| x.1).collect()
}

/// Window rectangles relative to one monitor, in its logical pixels.
pub fn windows_for(g: &Grab, wins: &[WinRect]) -> Vec<RelWin> {
    let (gw, gh) = (g.width as f64 / g.scale, g.height as f64 / g.scale);
    wins.iter().filter_map(|w| {
        let (x, y) = ((w.x - g.x) as f64 / g.scale, (w.y - g.y) as f64 / g.scale);
        let (ww, hh) = (w.w as f64 / g.scale, w.h as f64 / g.scale);
        if x >= gw || y >= gh || x + ww <= 0.0 || y + hh <= 0.0 { return None; }
        Some(RelWin { x, y, width: ww, height: hh, title: w.title.clone() })
    }).collect()
}

/// Crop a rectangle given in the grab's own pixels, clamped to the image.
pub fn crop(img: &RgbaImage, x: i64, y: i64, w: i64, h: i64) -> Option<RgbaImage> {
    let (iw, ih) = (img.width() as i64, img.height() as i64);
    let (x0, y0) = (x.clamp(0, iw), y.clamp(0, ih));
    let (x1, y1) = ((x + w).clamp(0, iw), (y + h).clamp(0, ih));
    if x1 - x0 < 2 || y1 - y0 < 2 { return None; }
    Some(image::imageops::crop_imm(img, x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32).to_image())
}

pub fn active_window() -> Option<RgbaImage> {
    let wins = windows();
    let w = wins.iter().find(|w| w.focused).or_else(|| wins.first())?;
    let g = grab_at(w.x + w.w as i32 / 2, w.y + w.h as i32 / 2)?;
    crop(&g.image, (w.x - g.x) as i64, (w.y - g.y) as i64, w.w as i64, w.h as i64)
}

pub fn encode_png(img: &RgbaImage) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let _ = img.write_to(&mut out, image::ImageFormat::Png);
    out.into_inner()
}

/// Fast JPEG for showing a frozen screen in the overlay (the crop uses the lossless grab).
pub fn encode_preview(img: &RgbaImage) -> Vec<u8> {
    encode_jpeg(&image::DynamicImage::ImageRgba8(img.clone()).to_rgb8(), 92)
}

pub fn encode_jpeg(rgb: &image::RgbImage, quality: u8) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    let _ = enc.encode_image(rgb);
    out.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_clamps_and_rejects_tiny() {
        let img = RgbaImage::new(100, 50);
        assert_eq!(crop(&img, -10, -10, 30, 30).unwrap().dimensions(), (20, 20));
        assert_eq!(crop(&img, 90, 40, 50, 50).unwrap().dimensions(), (10, 10));
        assert!(crop(&img, 99, 0, 10, 10).is_none());
    }

    #[test]
    fn windows_for_is_relative_and_scaled() {
        let g = Grab { x: 1000, y: 0, width: 2000, height: 1000, scale: 2.0, image: RgbaImage::new(1, 1) };
        let w = |x, y| WinRect { x, y, w: 400, h: 200, title: "t".into(), focused: false };
        let rel = windows_for(&g, &[w(1200, 100), w(0, 0), w(3000, 0)]);
        assert_eq!(rel.len(), 1);
        assert_eq!((rel[0].x, rel[0].y, rel[0].width, rel[0].height), (100.0, 50.0, 200.0, 100.0));
    }
}
